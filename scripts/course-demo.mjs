// An opt-in local walkthrough, not a second file service or a public preview.
// Both clients talk to the same disposable Worker. No real student work here.
import {createServer,request} from 'node:http';
import {spawn} from 'node:child_process';
import {mkdtemp,writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {createInterface} from 'node:readline/promises';
import {Writable} from 'node:stream';
import {fileURLToPath,pathToFileURL} from 'node:url';
import electron from 'electron';
import host from '../desktop/web-host.cjs';
import {courseFixture} from './course-fixture.mjs';

const root=path.resolve(fileURLToPath(new URL('../',import.meta.url)));
export async function preview(password){
  const course=await courseFixture(password);
  let files,origin,server;
  try{
    files=await host.startDesktopHost({appRoot:root});
    server=createServer((req,res)=>{
      if(req.headers.host!==origin.slice(7)||req.headers.origin&&req.headers.origin!==origin||
        !req.url?.startsWith('/')||req.url.startsWith('//')||req.url.includes('\\')){
        res.writeHead(403);res.end();return;
      }
      const api=req.url.startsWith('/courses/v1/');
      const target=new URL((api?course.base:files.origin)+req.url);
      const headers={};
      for(const key of ['content-length','content-type','authorization','x-course-version','x-course-name','range']){
        if(req.headers[key]&&(api||key==='range'))headers[key]=req.headers[key];
      }
      const outgoing=request(target,{method:req.method,headers},upstream=>{
        res.writeHead(upstream.statusCode,upstream.headers);upstream.pipe(res);
      });
      outgoing.on('error',()=>{if(!res.headersSent)res.writeHead(503);res.end();});
      req.pipe(outgoing);
    });
    await new Promise((ok,fail)=>{server.once('error',fail);server.listen(0,'127.0.0.1',ok);});
    origin='http://127.0.0.1:'+server.address().port;
    return {origin,async stop(){
      server.closeAllConnections();
      await new Promise(done=>server.close(done));await files.stop();await course.stop();
    }};
  }catch(error){server?.close();await files?.stop();await course.stop();throw error;}
}
async function main(){
  if(!process.stdin.isTTY)throw new Error('Use an interactive terminal. Do not pipe secrets into this command.');
  console.log('Temporary private classroom on this PC. All server data disappears on exit. Use made-up names and a throwaway password.');
  process.stdout.write('Choose the temporary teacher password (16–128 characters, hidden): ');
  const muted=new Writable({write(_chunk,_encoding,done){done();}});
  const terminal=createInterface({input:process.stdin,output:muted,terminal:true,historySize:0});
  let password;
  try{password=await terminal.question('');}finally{terminal.close();console.log();}
  if(password.length<16||password.length>128||password.trim()!==password)throw new Error('Use 16–128 characters without leading or trailing spaces.');
  const demo=await preview(password);password='';
  let done=false;
  async function stop(){if(done)return;done=true;await demo.stop();}
  process.once('SIGINT',stop);process.once('SIGTERM',stop);
  console.log('Open '+demo.origin+' → Home → Join a course / Entra nel corso → docente. Stop with Ctrl+C.');
  if(process.argv.includes('--desktop')){
    const profile=await mkdtemp(path.join(tmpdir(),'styk-course-local-'));
    await writeFile(path.join(profile,'stats-state.json'),JSON.stringify({v:1,enabled:false,noticeSeen:true}));
    const env={...process.env,STYK_COURSE_DEMO:'1',STYK_COURSE_TEST_ORIGIN:demo.origin,STYK_USER_DATA_DIR:profile,
      STYK_LIBRARY_DIR:path.join(profile,'library'),STYK_STARTUP_VIEW:'home'};
    delete env.ELECTRON_RUN_AS_NODE;
    spawn(electron,[root],{cwd:root,env,stdio:'ignore'}).on('error',()=>console.error('Could not launch the optional Electron preview.'));
  }
}
if(process.argv[1]&&pathToFileURL(process.argv[1]).href===import.meta.url)await main();
