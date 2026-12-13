// Isolated real workerd, D1 and R2 bindings. Never uses a Cloudflare login.
import {createRequire} from 'node:module';
import {readFile} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import {random,verifier} from '../course/secrets.mjs';

const requireWeb=createRequire(new URL('../web/package.json',import.meta.url));
export async function courseFixture(teacherPassword) {
  const {Miniflare,convertV4MiniflareOptions}=requireWeb('miniflare');
  const root=fileURLToPath(new URL('../course/',import.meta.url));
  const pepper=random(),password=teacherPassword||random(20),salt=random(16);
  const local=new Miniflare(convertV4MiniflareOptions({host:'127.0.0.1',port:0,modulesRoot:root,modules:['worker.mjs','secrets.mjs','deletion.mjs'].map(file=>({type:'ESModule',path:root+file})),
    compatibilityDate:'2026-09-10',d1Databases:['DB'],r2Buckets:['FILES'],
    bindings:{COURSE_NAME:'Animation lab',COURSE_PEPPER:pepper},verbose:false,logRequests:false}));
  try {
    const db=await local.getD1Database('DB');
    const schema=await readFile(new URL('../course/schema.sql',import.meta.url),'utf8');
    for(const stmt of schema.split('\n').filter(l=>l.trim()&&!l.startsWith('--')))await db.prepare(stmt).run();
    await db.prepare("INSERT INTO accounts(id,login,label,role,salt,digest) VALUES (?,'docente','Docente','teacher',?,?)")
      .bind(crypto.randomUUID(),salt,await verifier(pepper,password,salt)).run();
    const base=await local.ready;
    return {base:base.origin,password,db,bucket:await local.getR2Bucket('FILES'),stop:()=>local.dispose()};
  } catch(e){await local.dispose();throw e;}
}
