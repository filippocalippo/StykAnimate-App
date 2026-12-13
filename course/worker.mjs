// One private classroom per Worker/bucket/database. All authority comes from
// the session and database, never a project owner's ID supplied by the UI.
import {deletion} from './deletion.mjs';
import {hash,matches,random,recoveryKey,verifier} from './secrets.mjs';

// Lifetime ceiling across the entire installation, not per account or window.
// Both reads and writes count. Removing files never replenishes request units.
const MAX_OBJECT_REQUESTS = 100000;
// Leave a read-only window to open and export work when uploads hit the cap.
const MAX_UPLOAD_METER = MAX_OBJECT_REQUESTS - 10000;
const MAX_FILE = 32 * 1024 * 1024, API = '/courses/v1/';
const text = new TextDecoder();
const headers = {'Cache-Control':'private, no-store', 'X-Content-Type-Options':'nosniff',
  'Cross-Origin-Resource-Policy':'same-origin', 'Content-Security-Policy':"default-src 'none'; sandbox", 'X-Robots-Tag':'noindex'};
const answer = (value, status=200) => Response.json(value,{status,headers});
class Denied extends Error { constructor(status,reason){super(reason);this.status=status;} }
function ensure(condition, status=400, reason='invalid') { if (!condition) throw new Denied(status,reason); }
const field = (v, max=64) => {
  ensure(typeof v==='string' && v.trim().length && v.length<=max && !/[\u0000-\u001f\u007f]/.test(v));
  return v.trim();
};
// The note editor is multiline; all identifiers and filenames stay single-line.
const feedbackText = value => {
  ensure(typeof value==='string' && value.length<=400 && value.trim().length &&
    !/[\u0000-\u0009\u000b-\u001f\u007f]/.test(value));
  return value.trim();
};
function studentPassword(value){
  ensure(typeof value==='string'&&value.length>=12&&value.length<=128&&value.trim()===value&&!/[\u0000-\u001f\u007f]/.test(value),400,'password');
  return value;
}
const loginName = input => {const login=field(input,32).toLowerCase();ensure(/^[a-z0-9][a-z0-9._-]{2,31}$/.test(login));return login;};
const publicUser = ({id,label,login,role,team,active}) => ({id,label,login,role,team,active:Boolean(active)});
const visible = (p,u) => u.role==='teacher' || (!p.archived && (p.shared || (p.team?u.groups.includes(p.team):p.owner===u.id)));
const writable = (p,u) => !p.archived && !p.shared && (p.team ? u.groups.includes(p.team) || (u.role==='teacher' && p.owner===u.id) : p.owner===u.id);
const metadata = `SELECT p.id,p.owner,p.team,p.head,p.source,p.name,p.submitted,p.note,p.shared,p.updated,p.archived,
  v.bytes,
  CASE WHEN EXISTS(SELECT 1 FROM anonymous_credits c WHERE c.project=p.id AND c.v=0) THEN '—' ELSE a.label END AS author,
  CASE WHEN EXISTS(SELECT 1 FROM anonymous_credits c WHERE c.project=p.id AND c.v=v.v) THEN '—' ELSE writer.label END AS editor,
  EXISTS(SELECT 1 FROM file_previews f WHERE f.project=p.id AND f.v=p.head) AS preview,
  (SELECT n.id FROM file_notes n WHERE n.project=p.id ORDER BY n.id DESC LIMIT 1) AS lastNote
  FROM projects p JOIN accounts a ON p.owner=a.id JOIN versions v ON v.project=p.id AND v.v=p.head JOIN accounts writer ON writer.id=v.writer`;

async function json(request) {
  ensure(request.headers.get('content-type')?.split(';')[0]==='application/json',415);
  const size=Number(request.headers.get('content-length'));
  ensure(size>0 && size<=8192,413);
  let body;try {body=await request.json();} catch {throw new Denied(400,'invalid');}
  ensure(body && typeof body==='object' && !Array.isArray(body));
  return body;
}

async function route(req,env) {
  const url=new URL(req.url);
  ensure(url.pathname.startsWith(API),404);
  const path=url.pathname.slice(API.length), method=req.method;
  const db=env.DB;
  ensure(env.COURSE_PEPPER?.length>=32 && db && env.FILES,503,'unconfigured');
  if(method==='GET'&&path==='status')return answer({service:'styk-course-v1'});
  const sql=(q,...args)=>db.prepare(q).bind(...args);
  const first=(q,...values)=>sql(q,...values).first();
  const all=async(q,...values)=>(await sql(q,...values).all()).results;
  const now=Date.now();
  const quota=Number(env.MAX_COURSE_BYTES || 1073741824);
  ensure(Number.isSafeInteger(quota)&&quota>=MAX_FILE&&quota<=1073741824,503,'unconfigured');
  // Hash both limit keys, expiring the short windows so the store isn't a log of IPs/usernames.
  async function limit(key,max,interval) {
    const bucket = Math.floor(now/interval),id=await hash(env.COURSE_PEPPER+'|'+key+'|'+bucket);
    const row=await first('INSERT INTO attempts(key,attempts,expires) VALUES (?,1,?) ON CONFLICT(key) DO UPDATE SET attempts=attempts+1 RETURNING attempts',id,(bucket+1)*interval);
    ensure(row.attempts<=max,429,'slowDown');
  }
  // A setup ticket is not a session: it cannot read Home, files or recovery
  // material. Only a successful password choice can exchange it for access.
  const signedIn=async(who,token)=>answer({token,recoveryKey:await recoveryKey(env.COURSE_PEPPER,who.id),
    user:publicUser(who),title:env.COURSE_NAME || 'StykAnimate'});
  if(path==='login' && method==='POST'){
    await limit('address:'+ (req.headers.get('cf-connecting-ip') || 'local'),120,300000);
    const b=await json(req), login=loginName(b.login);
    ensure(typeof b.password==='string' && b.password.length<=128);
    await limit('account:'+ login,10,300000);
    const who=await first(`SELECT a.*,t.uid AS temporary FROM accounts a
      LEFT JOIN temporary_logins t ON t.uid=a.id WHERE a.login=?`,login);
    const digest=await verifier(env.COURSE_PEPPER,b.password,who?.salt||random(16));
    ensure(matches(digest,who?.digest||random()) && who?.active,401,'invalidLogin');
    const token=random(),setup=Boolean(who.temporary);
    const target=setup?'password_setups':'sessions';
    const result=await db.batch([sql('DELETE FROM sessions WHERE expires<=?',now),sql('DELETE FROM attempts WHERE expires<=?',now),
      sql('DELETE FROM password_setups WHERE expires<=?',now),
      sql(`INSERT INTO ${target}(key,uid,generation,expires)
        SELECT ?,id,generation,? FROM accounts WHERE id=? AND generation=? AND active=1`,
        await hash(token),now+(setup?600000:4*3600000),who.id,who.generation)]);
    ensure(result.at(-1).meta.changes,401,'invalidLogin');
    return setup?answer({setup:token,uid:who.id}):signedIn(who,token);
  }
  const authorization=req.headers.get('authorization')||'';
  ensure(/^Bearer [a-zA-Z0-9_-]{43}$/.test(authorization),401,'expired');
  const key=await hash(authorization.slice(7));
  if(path==='password'&&method==='POST'){
    const who=await first(`SELECT a.* FROM password_setups s JOIN accounts a ON a.id=s.uid
      JOIN temporary_logins t ON t.uid=a.id WHERE s.key=? AND s.expires>? AND a.active=1
      AND a.generation=s.generation AND a.role='student'`,key,now);
    ensure(who,401,'expired');
    await limit('choose:'+who.id,12,300000);
    const b=await json(req);
    ensure(Object.keys(b).length===1);
    const password=studentPassword(b.password);
    ensure(!/^studente[0-9]+password$/i.test(password)&&password.toLowerCase()!==who.login,400,'samePassword');
    const check=await verifier(env.COURSE_PEPPER,password,who.salt);
    ensure(!matches(check,who.digest),400,'samePassword');
    const salt=random(16),digest=await verifier(env.COURSE_PEPPER,password,salt),token=random();
    // Exactly one claimant wins. A reset/suspension or another completed
    // activation changes the generation; stale tickets cannot alter the winner.
    const result=await db.batch([
      sql(`UPDATE accounts SET digest=?,salt=?,generation=generation+1 WHERE id=? AND generation=? AND active=1
        AND EXISTS(SELECT 1 FROM password_setups WHERE key=? AND expires>?)`,
        digest,salt,who.id,who.generation,key,Date.now()),
      sql('DELETE FROM sessions WHERE uid=? AND generation<=?',who.id,who.generation),
      sql('DELETE FROM password_setups WHERE uid=? AND generation<=?',who.id,who.generation),
      sql('DELETE FROM temporary_logins WHERE uid=? AND EXISTS(SELECT 1 FROM accounts WHERE id=? AND salt=?)',who.id,who.id,salt),
      sql(`INSERT INTO sessions(key,uid,generation,expires)
        SELECT ?,id,generation,? FROM accounts WHERE id=? AND salt=? AND generation=? AND active=1`,
        await hash(token),now+4*3600000,who.id,salt,who.generation+1)
    ]);
    ensure(result[0].meta.changes&&result.at(-1).meta.changes,401,'expired');
    return signedIn(who,token);
  }
  const live=`SELECT a.id,a.login,a.label,a.team,a.role,a.active FROM sessions s JOIN accounts a ON a.id=s.uid
     WHERE s.key=? AND s.expires>? AND a.active=1 AND a.generation=s.generation
       AND NOT EXISTS(SELECT 1 FROM temporary_logins t WHERE t.uid=a.id)`;
  const user=await first(live,key,now);
  ensure(user,401,'expired');
  const teacher=user.role==='teacher';
  if(path==='logout' && method==='POST'){
    await sql('DELETE FROM sessions WHERE key=?',key).run();
    return answer({ok:true});
  }
  user.groups=teacher?[]:(await all('SELECT team FROM memberships WHERE uid=?',user.id)).map(g=>g.team);
  if(path==='home' && method==='GET'){
    // Seek by revision time + id. Never hide older files behind a hard cap.
    const cursor=url.searchParams.get('after'),args=teacher?[]:[user.id,user.id];
    const clauses=teacher?[]:[`p.archived=0 AND ((p.owner=? AND p.team='') OR p.shared=1 OR
      p.team IN (SELECT team FROM memberships WHERE uid=?))`];
    if(cursor){
      const [stamp,id]=cursor.split(':');
      ensure(Number.isSafeInteger(Number(stamp))&&/^[a-f0-9-]{36}$/.test(id));
      clauses.push('(p.updated,p.id)<(?,?)');args.push(Number(stamp),id);
    }
    const where=clauses.length?' WHERE '+clauses.join(' AND '):'';
    const rows=await all(metadata+where+' ORDER BY p.updated DESC,p.id DESC LIMIT 201',...args);
    const projects=rows.slice(0,200),last=projects.at(-1),after=rows.length>200?last.updated+':'+last.id:null;
    if(cursor)return answer({projects,after});
    const people=teacher?await all(`SELECT a.id,a.login,a.label,a.team,a.active,t.uid IS NOT NULL AS temporary
      FROM accounts a LEFT JOIN temporary_logins t ON t.uid=a.id WHERE a.role='student' ORDER BY a.label`):undefined;
    const space=teacher?{quota,used:(await first('SELECT bytes FROM course_usage WHERE id=1')).bytes}:undefined;
    const groups=teacher?await all('SELECT name,revision FROM course_groups ORDER BY name COLLATE NOCASE'):
      user.groups.sort().map(name=>({name}));
    if(teacher){
      const ids=new Map(groups.map(g=>[g.name,g.members=[]]));
      for(const row of await all('SELECT team,uid FROM memberships'))ids.get(row.team)?.push(row.uid);
    }
    const pendingDeletes=teacher?await all(`SELECT d.id,
      (SELECT count(*) FROM deletion_objects o WHERE o.job=d.job) AS remaining
      FROM student_deletions d WHERE d.completed IS NULL ORDER BY d.requested`):undefined;
    return answer({user:publicUser(user),projects,people,space,groups,pendingDeletes,after});
  }
  ensure(['GET','POST','PUT'].includes(method),405);
  if(method!=='GET')await limit('write:'+user.id,180,60000);
  if(path==='groups'&&method==='POST'){
    ensure(teacher,403,'denied');
    const b=await json(req),name=field(b.name,32).normalize('NFC');
    ensure(Array.isArray(b.members)&&b.members.length<=150);
    const members=[...new Set(b.members.map(v=>field(v)))];
    const valid=new Set((await all("SELECT id FROM accounts WHERE role='student'")).map(u=>u.id));
    ensure(members.every(id=>valid.has(id)));
    const existing=await first('SELECT name,revision FROM course_groups WHERE name=? COLLATE NOCASE',name);
    ensure(b.op==='create'||b.op==='update');
    if(b.op==='create')ensure(!existing,409,'groupExists');
    else ensure(existing?.name===name&&existing.revision===b.revision,409,'conflict');
    // Keep old clients' primary group consistent. Removing a member revokes
    // sessions, including an in-flight write's authorization. Addition is live.
    const rev=existing?.revision||1;
    const batch=[];
    if(!existing)batch.push(sql('INSERT OR IGNORE INTO course_groups(name,revision) VALUES(?,1)',name));
    const guard='EXISTS(SELECT 1 FROM course_groups WHERE name=? AND revision=?) AND EXISTS('+live+')';
    const test=[name,rev,key,Date.now()];
    const removal='SELECT uid FROM memberships WHERE team=? AND uid NOT IN (SELECT value FROM json_each(?))';
    const ids=JSON.stringify(members);
    batch.push(sql('DELETE FROM sessions WHERE uid IN ('+removal+') AND '+guard,name,ids,...test));
    batch.push(sql("UPDATE accounts SET generation=generation+1,team=CASE WHEN team=? THEN '' ELSE team END WHERE id IN ("+removal+') AND '+guard,name,name,ids,...test));
    batch.push(sql('DELETE FROM memberships WHERE team=? AND uid NOT IN (SELECT value FROM json_each(?)) AND '+guard,name,ids,...test));
    batch.push(sql('INSERT OR IGNORE INTO memberships(team,uid) SELECT ?,value FROM json_each(?) WHERE '+guard,name,ids,...test));
    batch.push(sql('UPDATE course_groups SET revision=revision+1 WHERE name=? AND '+guard,name,...test));
    const result=await db.batch(batch);
    ensure(result.at(-1).meta.changes>0,409,'conflict');
    return answer({name,revision:rev+1});
  }
  if(path==='profile'&&method==='POST'){
    ensure(!teacher,403,'denied');
    const b=await json(req);
    // A student edits the display label, never their login, id or membership.
    ensure(Object.keys(b).length===1&&typeof b.label==='string');
    const label=field(b.label.normalize('NFC'),48);
    ensure(!/[\u202a-\u202e\u2066-\u2069]/u.test(label)&&/\S/u.test(label.replace(/\p{Cf}/gu,'')));
    const result=await sql(`UPDATE accounts SET label=? WHERE id=? AND role='student'
      AND EXISTS(${live})`,label,user.id,key,Date.now()).run();
    ensure(result.meta.changes,401,'expired');return answer({label});
  }
  if(path==='students'&&method==='POST'){
    ensure(teacher,403,'denied');
    const b=await json(req);
    if(['deletionPreview','delete','cleanup'].includes(b.op)){
      return answer(await deletion(b,{db,bucket:env.FILES,sql,first,all,ensure,live,key,teacher:user.id}));
    }
    if(b.op==='batch'||b.op==='issue'){
      ensure(typeof b.batch==='string'&&/^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$/.test(b.batch));
      if(b.op==='batch'){
        ensure(Number.isInteger(b.count)&&b.count>=1&&b.count<=50,400,'batchLimit');
        // One SQLite write allocates the range. Include pre-existing accounts,
        // disabled logins and even reserved numbers that have not been issued.
        await sql(`INSERT OR IGNORE INTO student_batches(batch,teacher,first_no,amount,created)
          SELECT ?,?,highest+1,?,? FROM (SELECT max(
            coalesce((SELECT max(CAST(substr(login,9) AS INTEGER)) FROM accounts
              WHERE lower(login) GLOB 'studente[0-9]*' AND substr(login,9) NOT GLOB '*[^0-9]*'),0),
            coalesce((SELECT max(number) FROM student_deletions),0),
            coalesce((SELECT max(first_no+amount-1) FROM student_batches),0)) AS highest)
          WHERE highest<=999999999-? AND EXISTS(${live})`,b.batch,user.id,b.count,now,b.count,key,Date.now()).run();
      }
      const range=await first('SELECT first_no,amount FROM student_batches WHERE batch=? AND teacher=?',b.batch,user.id);
      ensure(range,409,'conflict');
      if(b.op==='batch'){
        ensure(range.amount===b.count,409,'conflict');
        return answer({first:range.first_no,count:range.amount});
      }
      // One KDF per request, as for individual creation. A retried issuance
      // never replaces credentials (not even after a manual password reset).
      ensure(Number.isInteger(b.index)&&b.index>=0&&b.index<range.amount);
      const n=range.first_no+b.index,login='studente'+n,salt=random(16);
      const digest=await verifier(env.COURSE_PEPPER,login+'password',salt);
      const result=await sql(`INSERT OR IGNORE INTO accounts(id,login,label,role,salt,digest)
        SELECT ?,?,?,'student',?,? WHERE NOT EXISTS(SELECT 1 FROM student_deletions WHERE number=?)
        AND EXISTS(${live})`,
        crypto.randomUUID(),login,'Studente '+n,salt,digest,n,key,Date.now()).run();
      if(!result.meta.changes){
        ensure(await first(live,key,Date.now()),401,'expired');
        ensure(await first("SELECT id FROM accounts WHERE login=? AND role='student'",login),409,'conflict');
      }
      return answer({login,created:Boolean(result.meta.changes)});
    }
    const other=b.id?await first("SELECT * FROM accounts WHERE id=? AND role='student'",field(b.id)):null;
    if(b.id)ensure(other,404,'missing');
    const team=b.team?field(b.team,32):'';
    if(b.op==='team'||b.op==='active'){
      ensure(other);
      if(b.op==='active')ensure(typeof b.active==='boolean');
      if(b.op==='team'&&team===other.team)return answer({ok:true});
      await db.batch([
        ...(b.op==='team'?[
          sql('DELETE FROM memberships WHERE uid=? AND team=?',other.id,other.team),
          ...(team?[sql('INSERT OR IGNORE INTO course_groups(name) VALUES(?)',team),
            sql('INSERT OR IGNORE INTO memberships(team,uid) VALUES(?,?)',team,other.id)]:[]),
          sql('UPDATE course_groups SET revision=revision+1 WHERE name IN (?,?)',team,other.team)]:[]),
        b.op==='active'?sql('UPDATE accounts SET active=?,generation=generation+1 WHERE id=?',Number(b.active),other.id):
          sql('UPDATE accounts SET team=?,generation=generation+1 WHERE id=?',team,other.id),
        sql('DELETE FROM password_setups WHERE uid=?',other.id),
        sql('DELETE FROM sessions WHERE uid=?',other.id)]);
      return answer({ok:true});
    }
    ensure((b.op==='create'&&!other)||(b.op==='reset'&&other));
    const login=other?.login||loginName(b.login),label=other?.label||field(b.label,48);
    const generated=!b.password, password=generated?random(15):b.password;
    studentPassword(password);
    if(other)ensure(!matches(await verifier(env.COURSE_PEPPER,password,other.salt),other.digest),400,'samePassword');
    const salt=random(16),digest=await verifier(env.COURSE_PEPPER,password,salt);
    if(other){
      const result=await db.batch([
        sql(`UPDATE accounts SET salt=?,digest=?,generation=generation+1 WHERE id=? AND role='student'
          AND EXISTS(${live})`,salt,digest,other.id,key,Date.now()),
        sql('INSERT OR REPLACE INTO temporary_logins(uid) SELECT id FROM accounts WHERE id=? AND salt=?',other.id,salt),
        sql('DELETE FROM password_setups WHERE uid=? AND EXISTS(SELECT 1 FROM accounts WHERE id=? AND salt=?)',other.id,other.id,salt),
        sql('DELETE FROM sessions WHERE uid=? AND EXISTS(SELECT 1 FROM accounts WHERE id=? AND salt=?)',other.id,other.id,salt)
      ]);
      ensure(result[0].meta.changes,401,'expired');
    }
    else {
      const uid=crypto.randomUUID();
      const suffix=/^studente([0-9]+)$/.exec(login);
      const number=suffix?Number(suffix[1]):-1;
      ensure(number<=999999999);
      // A manual login may advance the next batch but cannot take a reserved slot.
      const [row]=await db.batch([sql(`INSERT OR IGNORE INTO accounts(id,login,label,role,team,salt,digest)
        SELECT ?,?,?,'student',?,?,? WHERE NOT EXISTS(
          SELECT 1 FROM student_batches WHERE ? BETWEEN first_no AND first_no+amount-1)
          AND NOT EXISTS(SELECT 1 FROM student_deletions WHERE number=?)
          AND EXISTS(${live})`,uid,login,label,team,salt,digest,number,number,key,Date.now()),...(team?[
        sql('INSERT OR IGNORE INTO course_groups(name) SELECT ? WHERE EXISTS(SELECT 1 FROM accounts WHERE id=?)',team,uid),
        sql('INSERT INTO memberships(team,uid) SELECT ?,id FROM accounts WHERE id=?',team,uid),
        sql('UPDATE course_groups SET revision=revision+1 WHERE name=? AND EXISTS(SELECT 1 FROM accounts WHERE id=?)',team,uid)]:[])]);
      ensure(row.meta.changes,409,'duplicate');
    }
    return answer({login,generated:generated?password:undefined});
  }
  const match=/^projects\/(new|[a-f0-9-]{36})(?:\/(file|history|action|preview|notes))?$/.exec(path);
  ensure(match,404,'missing');
  const [,ref,what]=match,creating=ref==='new';
  const id=creating?crypto.randomUUID():ref;
  const project=creating?null:await first(metadata+' WHERE p.id=?',id);
  if(!creating)ensure(project&&visible(project,user),404,'missing');
  if(what==='preview'&&project&&!project.archived){
    const v=Number(url.searchParams.get('v'));
    ensure(v===project.head,409,'conflict');
    if(method==='GET'){
      const image=await first('SELECT jpeg FROM file_previews WHERE project=? AND v=?',id,v);
      ensure(image,404,'missing');
      return new Response(new Uint8Array(image.jpeg),{headers:{...headers,'Content-Type':'image/jpeg'}});
    }
    ensure(method==='PUT'&&writable(project,user),403,'denied');
    const length=Number(req.headers.get('content-length'));
    ensure(length>10&&length<=49152&&req.headers.get('content-type')==='application/octet-stream',413,'size');
    const jpeg=await req.arrayBuffer(),bytes=new Uint8Array(jpeg);
    ensure(bytes[0]===255&&bytes[1]===216&&bytes[2]===255&&bytes.at(-2)===255&&bytes.at(-1)===217,422,'format');
    const row=await sql(`INSERT INTO file_previews(project,v,jpeg)
      SELECT p.id,v.v,? FROM projects p JOIN versions v ON v.project=p.id AND v.v=p.head
      WHERE p.id=? AND p.head=? AND v.writer=? AND p.archived=0 AND p.shared=0 AND EXISTS(${live})
      ON CONFLICT(project) DO UPDATE SET v=excluded.v,jpeg=excluded.jpeg WHERE file_previews.v<excluded.v`,
      jpeg,id,v,user.id,key,Date.now()).run();
    ensure(row.meta.changes,409,'conflict');
    return answer({ok:true});
  }
  if(what==='notes'&&project&&method==='GET'){
    ensure(!project.shared||teacher,403,'denied');
    return answer(await all(`SELECT n.id,n.v,n.body,n.created,a.label AS author FROM file_notes n
      JOIN accounts a ON a.id=n.author WHERE n.project=? ORDER BY n.id DESC LIMIT 100`,id));
  }
  if(what==='file' && method==='GET' && project){
    ensure(!project.archived,404,'missing');
    const v=Number(url.searchParams.get('v')||project.head);
    ensure(!project.shared||teacher||v===project.head,403,'denied');
    const entry=await first('SELECT key FROM versions WHERE project=? AND v=?',id,v);
    ensure(entry,404,'missing');
    const budget=await sql(`UPDATE object_budget SET requests=requests+1
      WHERE id=1 AND requests<? AND EXISTS(${live})`,MAX_OBJECT_REQUESTS,key,Date.now()).run();
    ensure(budget.meta.changes,507,'quota');
    const object=await env.FILES.get(entry.key);
    ensure(object,503,'missing');
    return new Response(object.body,{headers:{...headers,'Content-Type':'application/octet-stream','Content-Length':String(object.size)}});
  }
  if(what==='history'&&method==='GET'&&project){
    ensure(!project.shared||teacher,403,'denied');
    return answer(await all('SELECT v,bytes,created FROM versions WHERE project=? ORDER BY v DESC LIMIT 100',id));
  }
  const usage='(SELECT bytes FROM course_usage WHERE id=1)';
  // Each object is immutable. Publish a new head only after R2 confirmation.
  // Both SQL statements run together and use the same expected revision.
  async function advance({target=id,base=0,object,bytes,create=null,sourceVersion=null}){
    // For copy/restore the source could have been retired while we were
    // awaiting the read. Pin the source in the very transaction adding a ref.
    const source=sourceVersion===null?'':` AND EXISTS(SELECT 1 FROM versions old JOIN projects src ON src.id=old.project
      WHERE old.project=? AND old.v=? AND old.key=? AND src.archived=0)`;
    const sourceArgs=sourceVersion===null?[]:[id,sourceVersion,object];
    const ops=[];
    if(create)ops.push(sql(`INSERT OR IGNORE INTO projects(id,name,owner,team,source,updated)
      SELECT ?,?,?,?,?,? WHERE ${usage}+?<=? AND EXISTS(${live})${source}`,target,create.name,user.id,create.team||'',create.source||null,now,bytes,quota,key,Date.now(),...sourceArgs));
    ops.push(sql(`INSERT INTO versions(project,v,key,bytes,writer,created)
      SELECT id,head+1,?,?,?,? FROM projects WHERE id=? AND head=? AND archived=0 AND shared=0
        AND ${usage}+?<=? AND EXISTS(${live})${source}`,object,bytes,user.id,now,target,base,bytes,quota,key,Date.now(),...sourceArgs));
    ops.push(sql(`UPDATE projects SET head=head+1,updated=? WHERE id=? AND head=? AND
      EXISTS(SELECT 1 FROM versions WHERE project=? AND v=? AND key=?)`,now,target,base,target,base+1,object));
    const result=await db.batch(ops);
    if(!result.at(-2).meta.changes){
      ensure(await first(live,key,Date.now()),401,'expired');
      ensure((await first('SELECT bytes FROM course_usage WHERE id=1')).bytes+bytes<=quota,507,'quota');
      if(create?.source){
        const prev=await first(metadata+' WHERE p.owner=? AND p.source=? AND p.archived=0 AND p.team=?',user.id,create.source,'');
        if(prev)return prev;
      }
      throw new Denied(409,'conflict');
    }
    return {id:target,head:base+1};
  }
  if(!what&&method==='PUT'){
    const base=Number(req.headers.get('x-course-version'));
    ensure(Number.isSafeInteger(base)&&base>=0&&req.headers.has('x-course-version'));
    ensure(creating?base===0:writable(project,user),403,'denied');
    ensure(!project||base===project.head,409,'conflict');
    let name='';if(creating){try{name=decodeURIComponent(req.headers.get('x-course-name')||'');}catch{throw new Denied(400,'invalid');}field(name,96);}
    const destination=creating?url.searchParams.get('team')||'':'';
    if(destination)ensure(teacher?await first('SELECT name FROM course_groups WHERE name=?',destination):user.groups.includes(destination),403,'denied');
    const bytes=Number(req.headers.get('content-length'));
    ensure(req.body && bytes>=8 && bytes<=MAX_FILE && Number.isSafeInteger(bytes),413,'size');
    ensure(req.headers.get('content-type')==='application/octet-stream',415);
    const object='versions/'+crypto.randomUUID();
    // Reserve the actual bytes and both billable operations (put + signature
    // read) together before R2. Concurrent, malformed or interrupted uploads
    // must not be able to outrun either limit.
    const reserved=await sql(`INSERT INTO object_reservations(key,bytes)
      SELECT ?,? FROM object_budget WHERE id=1 AND requests+2<=? AND bytes+?<=?
      AND ${usage}+?<=? AND EXISTS(${live})`,object,bytes,MAX_UPLOAD_METER,bytes,quota,bytes,quota,key,Date.now()).run();
    if(!reserved.meta.changes){
      ensure(await first(live,key,Date.now()),401,'expired');
      throw new Denied(507,'quota');
    }
    await env.FILES.put(object,req.body);
    try {
      const prefix=await env.FILES.get(object,{range:{offset:0,length:4}});
      ensure(prefix?.size===bytes && text.decode(await prefix.arrayBuffer())==='STYK',422,'format');
      const saved=await advance({base,object,bytes,create:creating?{name:name.trim(),team:destination}:null});
      return answer(saved);
    } catch(error) {
      // A transport failure can mean D1 committed but the reply was lost.
      // Only remove an object on an explicit rejection before publication.
      if(error instanceof Denied){
        await env.FILES.delete(object);
        await sql('DELETE FROM object_reservations WHERE key=?',object).run();
      }
      throw error;
    }
  }
  if(!project || what!=='action'||method!=='POST')throw new Denied(404,'missing');
  const b=await json(req), own=project.owner===user.id;
  const current=Number(b.base);
  // A later autosave is not a new submission. Attach feedback to the exact
  // submitted revision even if the student is already editing another one.
  if(b.op==='review'&&teacher&&project.submitted&&!project.archived){
    const result=await sql('UPDATE projects SET note=? WHERE id=? AND submitted=? AND archived=0 AND EXISTS('+live+')',
      feedbackText(b.note),id,Number(b.submitted),key,Date.now()).run();
    ensure(result.meta.changes,409,'conflict');return answer({ok:true});
  }
  ensure(current===project.head,409,'conflict');
  if(b.op==='comment'){
    ensure(teacher&&!project.archived&&!project.shared,403,'denied');
    const v=Number(b.v||project.head);
    const result=await sql(`INSERT INTO file_notes(project,v,author,body,created)
      SELECT p.id,v.v,?,?,? FROM projects p JOIN versions v ON v.project=p.id
      WHERE p.id=? AND v.v=? AND p.head=? AND p.archived=0 AND p.shared=0 AND EXISTS(${live})`,
      user.id,feedbackText(b.note),now,id,v,current,key,Date.now()).run();
    ensure(result.meta.changes,409,'conflict');return answer({ok:true});
  }
  if(b.op==='copy'){
    ensure(!project.archived);
    const v=Number(b.v||current);
    ensure((!project.shared||teacher||v===current)&&Number.isSafeInteger(v),403,'denied');
    const team=b.toTeam?(typeof b.toTeam==='string'?field(b.toTeam,32):user.team):'';
    ensure(!b.toTeam||team&&own&&!project.team&&!project.shared&&
      (teacher?await first('SELECT name FROM course_groups WHERE name=?',team):user.groups.includes(team)),403,'denied');
    const entry=await first('SELECT key,bytes FROM versions WHERE project=? AND v=?',id,v);
    ensure(entry,404,'missing');
    const copy=await advance({target:crypto.randomUUID(),sourceVersion:v,object:entry.key,bytes:entry.bytes,
      create:{name:b.name?field(b.name,96):project.name,team,source:project.shared&&!teacher?id:null}});
    if(project.preview&&v===current&&copy.head===1)await sql('INSERT OR IGNORE INTO file_previews(project,v,jpeg) SELECT ?,1,jpeg FROM file_previews WHERE project=? AND v=?',copy.id,id,v).run();
    return answer(copy);
  }
  if(b.op==='restore'){
    ensure((own||teacher)&&!project.archived&&!project.shared,403,'denied');
    const ver=await first('SELECT key,bytes FROM versions WHERE project=? AND v=?',id,Number(b.v));
    ensure(ver,404,'missing');
    return answer(await advance({base:current,sourceVersion:Number(b.v),object:ver.key,bytes:ver.bytes}));
  }
  const change=async(fields,...values)=>{
    const row=await sql('UPDATE projects SET '+fields+',updated=? WHERE id=? AND head=? AND EXISTS('+live+')',...values,now,id,current,key,Date.now()).run();
    ensure(row.meta.changes>0,409,'conflict');
    return answer({ok:true});
  };
  // Trash and undelete are staff actions, even for the student who made the file.
  if(b.op==='archive'&&teacher&&typeof b.value==='boolean')
    return change(`archived=?,shared=0,source=CASE WHEN ?=0 AND EXISTS(
      SELECT 1 FROM projects other WHERE other.owner=projects.owner AND other.source=projects.source
      AND other.id<>projects.id AND other.team='' AND other.archived=0) THEN NULL ELSE source END`,Number(b.value),Number(b.value));
  ensure(!project.archived,403,'denied');
  if(b.op==='publish'&&teacher&&own&&!project.team&&typeof b.value==='boolean')return change('shared=?',Number(b.value));
  if(b.op==='rename'&&(own||teacher))return change('name=?',field(b.name,96));
  if(b.op==='submit'&&!teacher&&writable(project,user))return change('submitted=head,note=NULL');
  throw new Denied(403,'denied');
}

export default {async fetch(request,env){
  try{return await route(request,env);}
  catch(error){return error instanceof Denied?answer({error:error.message},error.status):answer({error:'service'},503);}
}};
