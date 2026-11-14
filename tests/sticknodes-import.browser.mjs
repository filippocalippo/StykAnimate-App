import {chromium} from './support/playwright.mjs';
import assert from 'node:assert/strict';
import path from 'node:path';
import {readFile} from 'node:fs/promises';
// Stick Nodes projects imported in the browser build (docs/sticknodes-import.md): the engine's decoder runs in the import
// worker, the project opens, and every picture it holds is the file's own pixels in a PNG with the bytes this browser's
// compressor writes (`CompressionStream`, which the JavaScript importer used), so a picture is the same whichever path
// made it. The synthetic project holds an RGB and an RGBA sprite and a sprite group; the legacy one a background.
const fixture=JSON.parse(await readFile(path.resolve(import.meta.dirname,'sticknodes-synthetic.json'),'utf8'));
const browser=await chromium.launch({channel:'chrome',headless:true});
try{
  const page=await browser.newPage();
  await page.addInitScript({path:path.resolve(import.meta.dirname,'../src/devtools/early.js')});
  await page.goto(process.env.STYK_URL||'http://127.0.0.1:47843');await page.waitForFunction(()=>window.styk?.ready);
  for(const [name,base64,expected] of [['synthetic.stknds',fixture.base64,2],['legacy.stknds',fixture.legacyBase64,1]]){
    const result=await page.evaluate(async ({name,base64})=>{
      const source=Uint8Array.from(atob(base64),c=>c.charCodeAt(0));
      await styk.importFiles([new File([source],name)]);
      const report=styk.editor.report;
      const pictures=[...report.figure_types.flatMap(f=>f.image_assets??[]),...(report.backgrounds??[]).filter(b=>b.kind===1)];
      // What the JavaScript importer wrote: the scanlines through this page's own CompressionStream.
      const deflate=async data=>new Uint8Array(await new Response(new Blob([data]).stream().pipeThrough(new CompressionStream('deflate'))).arrayBuffer());
      const inflate=async data=>new Uint8Array(await new Response(new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate'))).arrayBuffer());
      const found=(haystack,needle)=>{outer:for(let i=0;i+needle.length<=haystack.length;i++){for(let j=0;j<needle.length;j++)if(haystack[i+j]!==needle[j])continue outer;return true;}return false;};
      const checks=[];
      for(const picture of pictures){
        const png=Uint8Array.from(atob(picture.data_url.slice('data:image/png;base64,'.length)),c=>c.charCodeAt(0)),view=new DataView(png.buffer);
        // One IHDR, then one IDAT of unfiltered scanlines: the pixels are the scanlines without their filter bytes.
        const channels=png[25]===6?4:3,stream=png.subarray(41,41+view.getUint32(33)),scan=await inflate(stream),stride=picture.width*channels;
        const pixels=new Uint8Array(stride*picture.height);
        for(let y=0;y<picture.height;y++){if(scan[y*(stride+1)]!==0)throw new Error('a filtered scanline');pixels.set(scan.subarray(y*(stride+1)+1,(y+1)*(stride+1)),y*stride);}
        const again=await deflate(scan);
        checks.push({size:`${picture.width}x${picture.height}x${channels}`,sameBytes:again.length===stream.length&&again.every((b,i)=>b===stream[i]),pixelsInFile:found(source,pixels)});
      }
      return {name:styk.editor.name,definitions:report.figure_types.length,keyframes:report.keyframes.length,checks};
    },{name,base64});
    assert.ok(result.definitions>0&&result.keyframes>0,`${name} opened: ${JSON.stringify(result)}`);
    assert.equal(result.checks.length,expected,`${name}: its pictures`);
    for(const check of result.checks){
      assert.ok(check.pixelsInFile,`${name}: a ${check.size} picture is the file's own pixels`);
      assert.ok(check.sameBytes,`${name}: a ${check.size} picture has the bytes this browser's compressor writes`);
    }
    console.log(`${name} opened (${result.definitions} definitions); its ${result.checks.length} picture(s) are the file's pixels, in this browser's PNG bytes.`);
  }
}finally{await browser.close();}
