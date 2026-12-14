// Independent FFmpeg + ffprobe checks for files produced by the real Android app, never by the verifier.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import path from 'node:path';

function run(exe, args) {
  const result = spawnSync(exe, ['-v', 'error', ...args], {windowsHide: true, timeout: 90000, maxBuffer: 16 * 1024 * 1024});
  if (result.error) throw result.error;
  assert.equal(result.status, 0, String(result.stderr));
  assert.equal(result.stderr.toString().trim(), '', 'Decoder reported ' + result.stderr);
  return result.stdout;
}

export function inspectCadence(file, codec, width, height, count, fps) {
  const {streams, frames} = JSON.parse(run('ffprobe', ['-show_entries',
    'stream=codec_name,codec_type,width,height,duration:frame=best_effort_timestamp_time', '-of', 'json', file]));
  assert.equal(streams.length, 1, 'Expected one silent video track');
  const stream = streams[0];
  assert.deepEqual([stream.codec_type, stream.codec_name, stream.width, stream.height], ['video', codec, width, height]);
  assert.equal(frames.length, count, 'Dropped or duplicated frames in ' + path.basename(file));
  const timestamps = frames.map(row => Number(row.best_effort_timestamp_time));
  assert.ok(timestamps.every((t, i) => Number.isFinite(t) && (!i || t > timestamps[i - 1])), 'Invalid PTS');
  // GIF is timestamped in 1/100 s increments. Each frame boundary should approximate
  // its distance from the *start*, not accumulate one rounding error per frame.
  const allowed = codec === 'gif' ? 0.005001 : 0.001;
  const duration = Number(stream.duration);
  const errors = [...timestamps, duration].map((x, i) => Math.abs(x - i / fps));
  const maxDriftMs = Math.max(...errors) * 1000;
  return {codec, width, height, frames: count, seconds: duration, expectedSeconds: count / fps,
    maxDriftMs, cadence: maxDriftMs <= allowed * 1000};
}

const side = 240 * 135, bytesPerFrame = side * 4;
function frames(file, sequence) {
  // Decode with original timestamps; deliberately disable frame-rate resampling in FFmpeg.
  const input = sequence ? ['-framerate', '24', '-start_number', '0'] : [];
  return run('ffmpeg', ['-nostdin', '-threads', '2', '-filter_threads', '2', ...input, '-i', file, '-an', '-vf', 'format=rgba,scale=240:135:flags=area,format=rgba',
    '-fps_mode', 'passthrough', '-f', 'rawvideo', '-pix_fmt', 'rgba', 'pipe:1']);
}

// This is a separate lossy-codec check, not D13. Measure how well the moving figure's dark ink
// overlaps the original, instead of letting the much larger white background hide a missing figure.
export function contentDifference(reference, actual) {
  assert.equal(actual.length, 48 * bytesPerFrame);
  assert.equal(reference.length, actual.length);
  const foreground = (bytes, i) => bytes[i + 3] * (765 - bytes[i] - bytes[i + 1] - bytes[i + 2]) > 255 * 3 * 64;
  let minOverlap = 1, minInk = Infinity, worstTick = 0;
  for (let tick = 0; tick < 48; tick++) {
    let both = 0, either = 0, visible = 0;
    for (let i = tick * bytesPerFrame; i < (tick + 1) * bytesPerFrame; i += 4) {
      const expected = foreground(reference, i), decoded = foreground(actual, i);
      if (expected || decoded) either++;
      if (expected && decoded) both++;
      if (decoded) visible++;
    }
    const overlap = both / Math.max(1, either);
    if (overlap < minOverlap) { minOverlap = overlap; worstTick = tick; }
    minInk = Math.min(minInk, visible);
  }
  return {minInk, minOverlap, worstTick, content: minInk >= 120 && minOverlap >= 0.80};
}

export function inspectMedia(dir) {
  const original = frames(path.join(dir, 'original', '%04d.png'), true);
  const inspect = (name, codec) => {
    const file = path.join(dir, name);
    return {...inspectCadence(file, codec, 960, 540, 48, 24), ...contentDifference(original, frames(file, false))};
  };
  return {gif: inspect('Walker.gif', 'gif'), mp4: inspect('Walker.mp4', 'h264'),
    cadenceGif: inspectCadence(path.join(dir, 'Cadence.gif'), 'gif', 320, 180, 144, 30)};
}
