import {messageError} from './localized-error.mjs';
/** Page-side owner of the Pivot codec worker.
 *
 * It creates the worker on first use, connects one MessagePort per job, and
 * applies cancellation. On a cross-origin isolated page each job carries a shared
 * flag: cancelling sets it, the codec stops the running request at its next
 * checkpoint, and the worker keeps its imported-source cache. Without shared memory
 * a running request cannot be interrupted, so cancelling the job that is running
 * stops the worker itself, and the next request starts a fresh one (the cache is
 * lost, as when the desktop codec service restarted). If other jobs are waiting on
 * the same worker, terminating would discard their requests, so the cancelled job is
 * only skipped and its running request finishes unobserved.
 */

/** Which codec profile this page runs: 'web' for the web build (marked
 * <meta name="styk-codec" content="browser">, or ?codec=browser on a development
 * page) and 'desktop' otherwise; the desktop app is always 'desktop'.
 * 'web' has the browser build's smaller limits, embeds an import's original in its
 * document and announces the converter's first download; 'desktop' has the desktop
 * limits. A project's original is carried by its document in both. */
export function codecProfile(scope = globalThis) {
  if (scope.stykDesktop) return 'desktop';
  const requested = new URLSearchParams(scope.location?.search ?? '').get('codec')
    ?? scope.document?.querySelector?.('meta[name="styk-codec"]')?.content;
  return requested === 'browser' ? 'web' : 'desktop';
}

/** How long the codec worker stays once no job needs it. It holds nothing between jobs (a Pivot project's original lives in its
 * document), but the memory of what it decoded cannot be given back: only ending the worker frees it (100 to 160 MiB of the
 * renderer after opening a Pivot project). */
const IDLE_STOP_MS = 2000;

export class BrowserCodecHost {
  #worker = null;
  #idle = null;
  #idleStopMs;
  #jobs = new Map();   // job id -> {worker its requests were sent to (null until it links), cancellation flag}
  #busyJob = null;
  #listeners = new Set();
  #createWorker;
  #limits;
  #sharedCancel;

  constructor({createWorker = () => new Worker(new URL('./codec-web-worker.mjs', import.meta.url),
    {type: 'module', name: 'StykAnimate Pivot codec'}), limits = codecProfile(),
  sharedCancel = globalThis.crossOriginIsolated === true && typeof SharedArrayBuffer === 'function', idleStopMs = IDLE_STOP_MS} = {}) {
    this.#idleStopMs = idleStopMs;
    this.#createWorker = createWorker;
    this.#limits = limits === 'web' ? 'web' : 'desktop';
    this.#sharedCancel = sharedCancel;
  }

  /** Progress of loading the codec, for the interface. */
  subscribe(listener) { this.#listeners.add(listener); return () => this.#listeners.delete(listener); }
  #emit(status) { for (const listener of this.#listeners) listener(status); }

  register(jobId) { clearTimeout(this.#idle); this.#idle = null; this.#jobs.set(jobId, {worker: null, flag: null, failPorts: []}); }

  /** A port for the worker running this job. Loading the codec waits for its first request. */
  link(jobId) {
    const job = this.#jobs.get(jobId);
    if (!job) throw messageError(new DOMException('', 'AbortError'), "errors.codecWebHost.theCodecJobWasCancelled", {});
    const {port1, port2} = new MessageChannel();
    const fail = new MessageChannel();
    const worker = this.#ensure();
    job.worker = worker;
    job.failPorts.push(fail.port2);
    job.flag ??= this.#sharedCancel ? new Int32Array(new SharedArrayBuffer(4)) : null;
    worker.postMessage({type: 'connect', jobId, port: port2, ...(job.flag ? {cancel: job.flag} : {})}, [port2]);
    return {fields: {codecPort: port1, codecFailPort: fail.port1}, transfer: [port1, fail.port1]};
  }

  #closeFailPorts(job, failure = null) {
    if (!job?.failPorts?.length) return;
    for (const port of job.failPorts) {
      try { if (failure) port.postMessage(failure); } catch { /* port already closed */ }
      try { port.close(); } catch { /* ignore */ }
    }
    job.failPorts.length = 0;
  }

  release(jobId) {
    const job = this.#jobs.get(jobId);
    if (job) {
      this.#closeFailPorts(job);
      this.#jobs.delete(jobId);
      this.#worker?.postMessage({type: 'release', jobId});
    }
    this.#stopWhenIdle();
  }

  /** Ends the worker once no job has needed it for a moment; the next job starts a fresh one. */
  #stopWhenIdle() {
    clearTimeout(this.#idle);
    this.#idle = null;
    if (!this.#idleStopMs || !this.#worker || this.#jobs.size) return;
    this.#idle = setTimeout(() => {
      this.#idle = null;
      if (!this.#jobs.size && !this.#busyJob) this.#stop('idle');
    }, this.#idleStopMs);
  }

  cancel(jobId) {
    const job = this.#jobs.get(jobId);
    if (!job) return;
    // The running worker might be terminated below, with no chance to reply.
    this.#closeFailPorts(job, {cancelled: true});
    this.#jobs.delete(jobId);
    this.#stopWhenIdle();
    // Seen by the codec at once, even while it is busy with this job's request.
    if (job.flag) Atomics.store(job.flag, 0, 1);
    if (!this.#worker) return;
    // Skip what is already queued for the job, then let the worker drop its port.
    this.#worker.postMessage({type: 'skip', jobId});
    this.#worker.postMessage({type: 'release', jobId});
    if (job.flag) return;
    // Stopping discards every request queued in this worker. Only jobs that sent
    // requests to it are affected; a job on a worker that already died is gone.
    const othersWaiting = [...this.#jobs.values()].some(other => other.worker === this.#worker);
    if (this.#busyJob === jobId && !othersWaiting) this.#stop('cancelled');
  }

  dispose() {
    for (const job of this.#jobs.values()) this.#closeFailPorts(job, {error: 'The Pivot converter stopped unexpectedly.'});
    this.#jobs.clear(); clearTimeout(this.#idle); this.#idle = null; this.#stop('disposed'); this.#listeners.clear();
  }

  #ensure() {
    if (this.#worker) return this.#worker;
    const worker = this.#createWorker();
    this.#worker = worker;
    worker.addEventListener('message', ({data}) => {
      if (this.#worker !== worker || !data) return;
      if (data.type === 'busy') this.#busyJob = data.jobId;
      else if (data.type === 'idle') this.#busyJob = null;
      else if (data.type === 'status') this.#emit(data);
    });
    const failed = event => {
      if (this.#worker !== worker) return;
      event?.preventDefault?.();
      const message = event?.message || 'The Pivot converter stopped unexpectedly.';
      for (const job of this.#jobs.values()) {
        if (job.worker === worker) this.#closeFailPorts(job, {error: message});
      }
      this.#emit({state: 'failed', message});
      this.#stop('failed');
    };
    worker.addEventListener('error', failed);
    worker.addEventListener('messageerror', failed);
    worker.postMessage({type: 'configure', limits: this.#limits});
    return worker;
  }

  #stop(reason) {
    const worker = this.#worker;
    this.#worker = null;
    this.#busyJob = null;
    worker?.terminate();
    if (worker) this.#emit({state: 'stopped', reason});
  }
}

let shared = null;
export function browserCodecHost() { return shared ??= new BrowserCodecHost(); }
