import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {importStickNodes} from '../src/sticknodes/adapter.mjs';
import {prepareLoadNow} from '../src/engine/engine-open.mjs';
import {newOwnedEditor} from './support/owned-editor.mjs';
import {geometryOfDocument} from './support/engine-geometry.mjs';
import {movieclipTime,movieclipAsset} from '../src/movieclips.mjs';
import {sticknodesDrawables,sticknodesSpriteAsset} from '../src/sticknodes/geometry.mjs';
import {synchronizeExistingDerived} from '../src/document-normalize.mjs';
import {documentChunks,applyDocumentChunk} from '../src/document-transport.mjs';
import {ImportClient} from '../src/import-client.mjs';
import {gzipSync} from 'node:zlib';
import {Worker} from 'node:worker_threads';
/** What an open of the document gives: the engine validates and normalizes it, and the editor's read view of it comes back. */
const prepareEditorLoad=document=>prepareLoadNow(structuredClone(document),{}).report;

export function syntheticNodes(){
 const i=n=>{const b=Buffer.alloc(4);b.writeInt32BE(n);return b;},f=n=>{const b=Buffer.alloc(4);b.writeFloatBE(n);return b;},color=Buffer.from([255,40,90,220]);
 const node=(root)=>Buffer.concat([Buffer.from([root?255:0]),i(root?0:7),Buffer.from([0,0,1,0]),f(0),f(0),f(1),f(root?0:80),f(root?0:80),i(4),i(4),f(root?0:30),color,i(root?1:0)]);
 return Buffer.concat([i(160),f(1),color,node(true),node(false)]);
}
// What the engine draws of the first pose (a movieclip's own contents are the stage's, not the interface's groups).
const geometry=doc=>geometryOfDocument(doc,doc.keyframes[0]);
test('invalid and cancelled imports reject before changing an editor',async()=>{
 await assert.rejects(importStickNodes(syntheticNodes().subarray(0,30),{filename:'broken.nodes'}));
 const controller=new AbortController();controller.abort();await assert.rejects(importStickNodes(syntheticNodes(),{signal:controller.signal}),{name:'AbortError'});
});
test('synthetic full project retains real clip assets, sprites, text, transport and native roundtrip geometry',async()=>{
 const fixture=JSON.parse(await readFile(new URL('./sticknodes-synthetic.json',import.meta.url))),result=await importStickNodes(Buffer.from(fixture.base64,'base64'),{filename:'synthetic.stknds'}),doc=result.document;
 prepareEditorLoad(doc);const clips=doc.figure_types.filter(f=>movieclipAsset(f));assert.equal(clips.length,2);assert.ok(doc.figure_types.some(f=>f.image_assets.length));assert.ok(doc.figure_types.some(f=>f.text_assets.length));
 let transferred;for(const chunk of documentChunks(doc,{maxBytes:2048}))transferred=applyDocumentChunk(transferred,chunk);prepareEditorLoad(transferred);
 const before=geometry(doc).drawables.map(d=>[d.type,d.points]);synchronizeExistingDerived(transferred);assert.deepEqual(geometry(transferred).drawables.map(d=>[d.type,d.points]),before);
 const editor=newOwnedEditor();editor.load(transferred);editor.enterMovieclip(clips[0].figure_type_id);const duration=editor.totalTicks;editor.select(editor.evaluatedFrame.objects[0].unique_id);editor.moveSelection(4,5);editor.leaveMovieclip();editor.undo();editor.redo();assert.equal(movieclipAsset(editor.report.figure_types.find(f=>f.figure_type_id===clips[0].figure_type_id)).duration,duration);
});
test('editing an imported figure that a movieclip also uses saves a reopenable project',async()=>{
 const fixture=JSON.parse(await readFile(new URL('./sticknodes-synthetic.json',import.meta.url))),{document:doc}=await importStickNodes(Buffer.from(fixture.base64,'base64'),{filename:'synthetic.stknds'});
 let transferred;for(const chunk of documentChunks(doc,{maxBytes:2048,sharedFigures:true}))transferred=applyDocumentChunk(transferred,chunk);
 const editor=newOwnedEditor();editor.load(transferred);
 const object=editor.frame.objects.find(o=>!movieclipAsset(editor.report.figure_types.find(f=>f.figure_type_id===o.figure_type_id))&&editor.report.figure_types.some(f=>movieclipAsset(f)?.document.keyframes.some(k=>k.objects.some(c=>c.figure_type_id===o.figure_type_id))));
 assert.ok(object,'fixture scene and movieclip share a figure type');
 const reopen=()=>prepareEditorLoad(JSON.parse(JSON.stringify(editor.serialize())));
 editor.select(object.unique_id);const root=editor.figure.segments[0].segment_id;
 editor.addSegments([{parentId:root,type:'circle',length:40}]);reopen();
 editor.undo();reopen();
});
test('source shape primitives use shared geometry and preserve transparent circle holes',()=>{
 const s={seg:{segment_id:1,primitive_code:3,_sticknodes:{kind:'triangle'}},obj:{scale:2},points:[],start:{x:0,y:0},end:{x:100,y:0},angle:0,length:100,thickness:20};
 assert.deepEqual(sticknodesDrawables(s)[0].points,[{x:0,y:-10},{x:0,y:10},{x:100,y:0}]);
 s.seg._sticknodes={kind:'circle',use_circle_outline:true,circle_is_hollow:true,outline:[1,2,3]};const ring=sticknodesDrawables(s)[0];assert.equal(ring.seg.segment_kind,'circleClear');assert.equal(ring.length,100);assert.equal(ring.thickness,20);
 const a=sticknodesSpriteAsset({width:40,height:20},{_sticknodesSprite:{ratio:3,pivotX:.25,pivotY:.75}});assert.equal(a.display_height,60);assert.deepEqual(a.anchor_start,{x:10,y:15});
});
test('imported figure normalization preserves its artwork',async()=>{
 const {document:doc}=await importStickNodes(syntheticNodes(),{filename:'rig.nodes'});const artwork=()=>JSON.stringify(geometry(doc).drawables.map(d=>[d.type,d.start,d.end,d.points]));const before=artwork();synchronizeExistingDerived(doc);assert.equal(artwork(),before);assert.ok(JSON.parse(before).length>0);
});
test('native clip engine retains source FPS, loop, single and hold semantics',()=>{
 const asset={duration:20,document:{fps:10}},settings={start:5,offset:2,speed:1,mode:'loop'};
 assert.equal(movieclipTime(asset,settings,29,24),12);assert.equal(movieclipTime(asset,{...settings,mode:'single'},29,24),2);assert.equal(movieclipTime(asset,{...settings,mode:'hold'},1000,24),19);
});

const fixtureBytes=async key=>Buffer.from(JSON.parse(await readFile(new URL('./sticknodes-synthetic.json',import.meta.url)))[key],'base64');
const relabel=(bytes,version,build)=>{const out=Buffer.from(bytes);out.writeInt32BE(version);out.writeInt32BE(build,4);return out;};
// Where the figures a project embeds start: their version and build (431/117) after the project's own header.
const embeddedFigures=bytes=>{const profile=Buffer.from([0,0,1,0xaf,0,0,0,0x75]),at=[];for(let i=bytes.indexOf(profile,1);i>0;i=bytes.indexOf(profile,i+1))at.push(i);return at;};
function syntheticClip(nodes,version=431,build=117){
 const i=n=>{const b=Buffer.alloc(4);b.writeInt32BE(n);return b;},f=n=>{const b=Buffer.alloc(4);b.writeFloatBE(n);return b;},str=s=>Buffer.concat([i(Buffer.byteLength(s)),Buffer.from(s)]);
 return Buffer.concat([i(version),i(build),str('Synthetic clip'),i(1),i(1),i(0),i(0),i(0),i(0),i(0),i(24),i(2),Buffer.from([0,0]),i(1),str('Synthetic rig'),nodes,f(1),f(0),f(1),i(-1),i(0),i(0)]);
}
test('untested figure versions and profile combinations attempt raw and compressed decoding',async()=>{
 const nodes=await fixtureBytes('modernNodesBase64'),known=await importStickNodes(nodes,{filename:'known.nodes'});
 assert.ok(!known.warnings.some(w=>w.code==='UNVERIFIED_LAYOUT'));
 for(const [version,build] of [[500,200],[434,120],[431,118],[2147483647,2147483647]])for(const gzip of [false,true]){
  const future=relabel(nodes,version,build),original=Buffer.from(future),result=await importStickNodes(gzip?gzipSync(future):future,{filename:'future.nodes'});
  prepareEditorLoad(result.document);assert.deepEqual(geometry(result.document).drawables.map(d=>d.points),geometry(known.document).drawables.map(d=>d.points));assert.deepEqual(future,original);
  assert.ok(result.warnings.some(w=>w.code==='UNVERIFIED_LAYOUT'));const meta=result.document.figure_types[0]._styk.sticknodesImport;
  assert.equal(meta.profile,`${version}-${build}`);assert.equal(meta.layoutGuesses[0].profile,meta.profile);
  synchronizeExistingDerived(result.document);assert.ok(result.document._styk.sticknodes.layoutGuesses.length);
 }
});
test('untested full projects and movie clips use existing layouts and retain their true profiles',async()=>{
 const nodes=await fixtureBytes('modernNodesBase64'),project=await fixtureBytes('latestBase64');
 for(const [filename,bytes] of [['future.stknds',project],['future.nodemc',syntheticClip(nodes)]]){
  const known=await importStickNodes(bytes,{filename}),future=relabel(bytes,500,200),progress=[],direct=await importStickNodes(future,{filename,onProgress:p=>progress.push(p)});
  assert.equal(direct.document._styk.sticknodes.profile,'500-200');assert.ok(progress.some(p=>p.phase.includes('untested')));
  const result=await importStickNodes(gzipSync(future),{filename});prepareEditorLoad(result.document);
  assert.equal(result.kind,known.kind);assert.equal(result.document.figure_types.length,known.document.figure_types.length);assert.equal(result.document.keyframes.length,known.document.keyframes.length);
  assert.deepEqual(geometry(result.document).drawables.map(d=>d.points),geometry(known.document).drawables.map(d=>d.points));assert.ok(result.warnings.some(w=>w.code==='UNVERIFIED_LAYOUT'));
 }
});
test('known containers also attempt untested independently versioned embedded figures',async()=>{
 const bytes=await fixtureBytes('latestBase64'),figures=embeddedFigures(bytes);assert.equal(figures.length,2);
 for(const start of figures){bytes.writeInt32BE(500,start);bytes.writeInt32BE(200,start+4);}
 const result=await importStickNodes(bytes,{filename:'mixed.stknds'});prepareEditorLoad(result.document);
 assert.equal(result.document._styk.sticknodes.profile,'431-117');assert.deepEqual(result.document._styk.sticknodes.layoutGuesses,[{format:'nodes',profile:'500-200',assumption:'existing-version-branches'}]);
 assert.ok(result.warnings.some(w=>w.code==='UNVERIFIED_LAYOUT'));
});
test('best-effort attempts still reject incompatible bodies, truncation and trailing bytes',async()=>{
 // A corrupt figure count and a dangling asset reference are refused as well: the engine's recorded cases
 // future-project-bad-count and future-project-bad-reference (engine/crates/styk-sticknodes/tests/fixtures) state them.
 const project=relabel(await fixtureBytes('latestBase64'),500,200),editor=newOwnedEditor(),before=editor.serialize();
 for(const bytes of [project.subarray(0,project.length-1),Buffer.concat([project,Buffer.from([7])])])await assert.rejects(importStickNodes(bytes,{filename:'future.stknds'}),e=>!e.code?.startsWith('UNSUPPORTED_'));
 const badNode=relabel(await fixtureBytes('modernNodesBase64'),500,200);badNode[16]=99;await assert.rejects(importStickNodes(badNode,{filename:'future.nodes'}));
 const clip=syntheticClip(await fixtureBytes('modernNodesBase64'),500,200);await assert.rejects(importStickNodes(Buffer.concat([clip,Buffer.from([7])]),{filename:'future.nodemc'}),{code:'TRAILING_MOVIECLIP_BYTES'});
 assert.deepEqual(editor.serialize(),before);
});
test('rig duplication, deletion and undo keep per-pose imported shape metadata attached to handles',async()=>{
 const {document:doc}=await importStickNodes(syntheticNodes(),{filename:'rig.nodes'});doc.keyframes[0].objects[0]._sticknodesShapes={1:{kind:'rounded-segment',sagitta:15}};
 const editor=newOwnedEditor();editor.load(doc);editor.select(1,0);editor.duplicateSegment();assert.equal(Object.keys(editor.object._sticknodesShapes).length,2);
 editor.select(1,0);editor.deleteSegment();assert.equal(Object.keys(editor.object._sticknodesShapes).length,1);editor.undo();assert.equal(Object.keys(editor.object._sticknodesShapes).length,2);editor.redo();prepareEditorLoad(editor.report);
});

test('Set Origin preserves imported asymmetric artwork, curves and per-pose shapes',async()=>{
 const shapes=[{kind:'triangle',right_triangle_direction:1},{kind:'ellipse',half_arc:true},{kind:'trapezoid',sagitta:15,trapezoid_is_rounded_start:true},{kind:'rounded-segment',sagitta:20},{kind:'segment',connector:true,drawRatio:1.5,drawLength:120}];
 // The drawn points in a stable order; re-rooting rounds a root to a float32, so they agree to a thousandth of a unit.
 const points=doc=>geometry(doc).drawables.flatMap(d=>d.points.map(p=>[p.x,p.y])).sort((a,b)=>Math.round(a[0]*100)-Math.round(b[0]*100)||Math.round(a[1]*100)-Math.round(b[1]*100));
 const same=(actual,expected,message)=>{assert.equal(actual.length,expected.length,message);actual.forEach((p,i)=>p.forEach((v,k)=>assert.ok(Math.abs(v-expected[i][k])<.002,`${message} ${i}/${k}: ${v} vs ${expected[i][k]}`)));};
 for(const shape of shapes)for(const override of [false,true]){
  const {document:doc}=await importStickNodes(syntheticNodes(),{filename:'rig.nodes'}),seg=doc.figure_types[0].segments[0];
  seg.primitive_code=shape.kind==='rounded-segment'?0:shape.kind==='segment'?6:3;seg._sticknodes=shape;
  if(override)doc.keyframes[0].objects[0]._sticknodesShapes={1:{...shape,sagitta:shape.sagitta?shape.sagitta*2:undefined}};
  const editor=newOwnedEditor();editor.load(doc);editor.select(1,0);const before=points(editor.report);editor.setOrigin(1);
  same(points(editor.report),before,`${shape.kind}, override=${override}`);prepareEditorLoad(editor.report);
  editor.undo();same(points(editor.report),before,'undo');editor.redo();same(points(editor.report),before,'redo');
 }
});

test('legacy embedded RGB backgrounds survive conversion and native normalization',async()=>{
 const fixture=JSON.parse(await readFile(new URL('./sticknodes-synthetic.json',import.meta.url))),result=await importStickNodes(Buffer.from(fixture.legacyBase64,'base64'),{filename:'legacy.stknds'});
 const doc=result.document,bg=doc.backgrounds.find(b=>b.kind===1);assert.ok(bg?.data_url.startsWith('data:image/png;base64,iVBOR'));assert.equal(bg.width,1);assert.equal(bg.height,1);
 assert.equal(doc.keyframes[0].background_id,bg.background_id);assert.ok(result.warnings.some(w=>w.code==='LEGACY_BACKGROUND_FIT'));
 synchronizeExistingDerived(doc);prepareEditorLoad(doc);assert.equal(doc.backgrounds.find(b=>b.kind===1).data_url,bg.data_url);
});

function mockImportWorker(t){
 const original=globalThis.Worker;
 globalThis.Worker=class extends EventTarget{messages=[];postMessage(m){this.messages.push(m);}terminate(){}reply(data){this.dispatchEvent(new MessageEvent('message',{data}));}};
 t.after(()=>{if(original===undefined)delete globalThis.Worker;else globalThis.Worker=original;});
 const client=new ImportClient({baseURL:'http://localhost',timeoutMs:1000});t.after(()=>client.dispose());return client;
}
test('worker progress and cancellation cannot complete or replace the next import',async t=>{
 const client=mockImportWorker(t),progress=[],request=client.importFile(new File([syntheticNodes()],'a.nodes'),{entryIndex:3,onProgress:p=>progress.push(p)}),rejected=assert.rejects(request,{name:'AbortError'});
 await new Promise(r=>setImmediate(r));const first=client.worker.messages[0];assert.equal(first.entryIndex,3);
 client.worker.reply({id:first.id,progress:{phase:'Parsing',progress:.2}});assert.equal(progress.length,1);assert.equal(client.pending.size,1);
 client.cancelPending();await rejected;const next=client.importFile(new File([syntheticNodes()],'b.nodes'));await new Promise(r=>setImmediate(r));const second=client.worker.messages.at(-1);
 client.worker.reply({id:first.id,ok:true,result:{filename:'stale.nodes'}});assert.equal(client.pending.size,1);
 client.worker.reply({id:second.id,ok:true,result:{filename:'b.nodes'}});assert.equal((await next).filename,'b.nodes');assert.equal(client.pending.size,0);
});
test('cancelling while file bytes are being read never dispatches stale decoding work',async t=>{
 const client=mockImportWorker(t);let finish;const request=client.importFile({name:'a.stknds',size:16,arrayBuffer:()=>new Promise(r=>finish=r)}),rejected=assert.rejects(request,{name:'AbortError'});
 client.cancelPending();finish(new ArrayBuffer(16));await rejected;assert.equal(client.worker.messages.length,0);
});
test('a decode running in the codec module stops at the shared flag the page sets',async()=>{
 // The decode is one call into the engine's module: a cancel message cannot reach it, the page's shared flag can.
 const cancel=new Int32Array(new SharedArrayBuffer(4)),bytes=await fixtureBytes('base64');
 await assert.rejects(importStickNodes(bytes,{filename:'synthetic.stknds',cancel,onProgress:()=>Atomics.store(cancel,0,1)}),{name:'AbortError'});
 Atomics.store(cancel,0,0);assert.equal((await importStickNodes(bytes,{filename:'synthetic.stknds',cancel})).kind,'styk');
});

// The 3000-frame project of docs/sticknodes-import.md's timing: the synthetic project's one main frame (bytes 2986-4274
// of latestBase64, after its frame count at 2982) repeated, then its trailer.
async function repeatedProject(times){
 const b=await fixtureBytes('latestBase64'),count=Buffer.alloc(4);assert.equal(b.readInt32BE(2982),1,'the main timeline holds one frame');count.writeInt32BE(times);
 return Buffer.concat([b.subarray(0,2982),count,...Array(times).fill(b.subarray(2986,4274)),b.subarray(4274)]);
}
/** Imports `bytes` on a thread of its own; `cancelAfter` frame-conversion reports, this thread sets the shared flag. */
function threadImport(bytes,cancelAfter=Infinity){
 return new Promise((resolve,reject)=>{
  const cancel=new Int32Array(new SharedArrayBuffer(4)),worker=new Worker(new URL('./support/sticknodes-import-thread.mjs',import.meta.url),{workerData:{bytes,filename:'repeated.stknds',cancel}});
  let reports=0,cancelledAt=null;
  worker.on('message',message=>{
   if(message.phase==='Converting stored animation frames'&&++reports===cancelAfter){cancelledAt=performance.now();Atomics.store(cancel,0,1);}
   if(message.done||message.error){worker.terminate();resolve({...message,reports,afterCancel:cancelledAt===null?null:performance.now()-cancelledAt});}
  });
  worker.on('error',reject);
 });
}
test('an import cancelled halfway stops at once and gives no document',async t=>{
 // Slower than most unit tests (two decodes of 3000 frames, about 2 s): it is the size where cancelling matters.
 const bytes=await repeatedProject(3000),whole=await threadImport(bytes);
 assert.equal(whole.done,true);assert.ok(whole.keyframes>=3000,`${whole.keyframes} keyframes`);
 // A report comes every 16 converted frames: halfway is the 94th of about 188.
 const cancelled=await threadImport(bytes,Math.round(whole.reports/2));
 t.diagnostic(`whole import ${whole.ms.toFixed(0)} ms (${whole.reports} reports); cancelled at report ${cancelled.reports}, stopped ${cancelled.afterCancel?.toFixed(1)} ms after the flag`);
 assert.equal(cancelled.error,'AbortError','a cancelled import gives no document');
 assert.ok(cancelled.reports<whole.reports,`it stopped before the end (${cancelled.reports} of ${whole.reports} reports)`);
 assert.ok(cancelled.afterCancel<Math.max(100,whole.ms/4),`it stopped ${cancelled.afterCancel.toFixed(1)} ms after the flag (a whole import takes ${whole.ms.toFixed(0)} ms)`);
});
