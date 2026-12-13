import assert from 'node:assert/strict';
import {courseFixture} from './course-fixture.mjs';
import {drain} from '../course/deletion.mjs';

const fixture=await courseFixture();
try {
  const base=fixture.base+'/courses/v1/';
  const call=async (path,token,body,expected=200)=>{
    const upload=body instanceof Blob;
    const r=await fetch(base+path,{method:upload?'PUT':body?'POST':'GET',headers:{
      ...(token?{authorization:'Bearer '+token}:{}),
      ...(upload?{'x-course-name':'First','x-course-version':String(body.v),'content-type':'application/octet-stream'}:body?{'content-type':'application/json'}:{})},
    body:upload?body:body?JSON.stringify(body):undefined});
    const result=r.headers.get('content-type').includes('json')?await r.json():await r.text();
    assert.equal(r.status,expected,path+' '+r.status+' '+(result.error??''));
    assert.equal(r.headers.get('cache-control'),'private, no-store');return result;
  };
  const upload=(v,x='data')=>Object.assign(new Blob(['STYK'+x]),{v});
  await call('home',null,null,401);
  const teacher=(await call('login',null,{login:'docente',password:fixture.password})).token;
  const make=login=>call('students',teacher,{op:'create',login,label:'Example',team:login==='beta'?'B':'A'});
  const one=await make('alpha'),two=await make('beta'),mate=await make('gamma');
  await call('students',teacher,{op:'create',login:'alpha',label:'Example'},409);
  const secrets=new WeakMap();
  const sign=async u=>{
    const auth=await call('login',null,{login:u.login,password:secrets.get(u)||u.generated});
    if(auth.token)return auth.token;
    assert(auth.setup&&!auth.recoveryKey&&!auth.user);
    const password=crypto.randomUUID(),session=await call('password',auth.setup,{password});
    secrets.set(u,password);return session.token;
  };
  const a=await sign(one),b=await sign(two);let g=await sign(mate);
  await call('students',a,{op:'create',login:'nope',label:'Another'},403);
  const h=await call('home',teacher);
  assert(!JSON.stringify(h).includes(one.generated));assert(!('digest' in h.people[0]));assert.equal(h.people.length,3);
  const student=h.people.find(p=>p.login==='alpha');
  // Number-only batches reserve disjoint ranges even on simultaneous requests.
  const reserve=(count,batch=crypto.randomUUID())=>({op:'batch',batch,count});
  const issue=(group,index)=>({op:'issue',batch:group.batch,index});
  const ten=reserve(10),five=reserve(5);
  await call('students',a,ten,403);
  for(const n of [0,-1,'2',1.5,51])await call('students',teacher,reserve(n),400);
  const range=await call('students',teacher,ten);
  assert.deepEqual(range,{first:1,count:10});
  assert.deepEqual(await call('students',teacher,ten),range);
  await call('students',teacher,{...ten,count:3},409);
  await call('students',a,issue(ten,0),403);
  await call('students',teacher,issue(ten,10),400);
  await call('students',teacher,{op:'create',login:'studente7',label:'Reserved'},409);
  const issued=await Promise.all([0,0].map(i=>call('students',teacher,issue(ten,i))));
  assert.equal(issued.filter(r=>r.created).length,1);
  assert(issued.every(r=>Object.keys(r).length===2&&r.login==='studente1'));
  for(let i=1;i<10;i++)assert.equal((await call('students',teacher,issue(ten,i))).login,'studente'+(1+i));
  assert.deepEqual(await call('students',teacher,five),{first:11,count:5});
  for(let i=0;i<5;i++)assert.equal((await call('students',teacher,issue(five,i))).login,'studente'+(11+i));
  // A disabled, manually issued higher number still pushes the counter ahead.
  await make('Studente27');
  const disabled=(await call('home',teacher)).people.find(u=>u.login==='studente27');
  await call('students',teacher,{op:'active',id:disabled.id,active:false});
  const pending=await Promise.all([reserve(3),reserve(3)].map(q=>call('students',teacher,q)));
  assert.deepEqual(pending.map(r=>r.first).sort((a,b)=>a-b),[28,31]);
  assert.equal((await call('students',teacher,reserve(1))).first,34);

  const username='studente11',initial=username+'password';
  const challenge=await call('login',null,{login:username,password:initial});
  assert(challenge.setup&&!challenge.token&&!challenge.recoveryKey&&!challenge.user);
  await call('home',challenge.setup,null,401);
  await call('profile',challenge.setup,{label:'Example'},401);
  await call('projects/new',challenge.setup,upload(0),401);
  await call('password',challenge.setup,{password:initial},400);
  const privatePassword=crypto.randomUUID();
  const account=await call('password',challenge.setup,{password:privatePassword});
  await call('password',challenge.setup,{password:crypto.randomUUID()},401);
  await call('login',null,{login:username,password:initial},401);
  assert.equal(account.user.role,'student');
  await call('profile',teacher,{label:'Example'},403);
  for(const body of [{label:' '},{label:'\u200B'},{label:'x'.repeat(49)},{label:'x\ny'},
    {id:student.id,label:'Other'},{login:'other',label:'New'},{label:'Other',role:'teacher'}]){
    await call('profile',account.token,body,400);
  }
  await call('profile',account.token,{label:'  Lucia G.  '});
  const view=(await call('home',account.token)).user;
  assert.equal(view.label,'Lucia G.');assert.equal(view.id,account.user.id);assert.equal(view.login,username);
  assert.equal(view.role,'student');
  const roster=(await call('home',teacher)).people;
  assert.equal(roster.find(u=>u.id===view.id).label,view.label);
  assert(!JSON.stringify(roster).includes(initial));
  // A teacher can set or generate a new temporary password. Earlier sessions
  // and unfinished setup tickets cannot survive a reset or suspension.
  const temp=crypto.randomUUID(),resetRequest={op:'reset',id:view.id,password:temp};
  await call('students',a,resetRequest,403);
  const resetReceipt=await call('students',teacher,resetRequest);
  assert(!JSON.stringify(resetReceipt).includes(temp));
  await call('home',account.token,null,401);
  await call('login',null,{login:username,password:privatePassword},401);
  const resetLogin={login:username,password:temp};
  const retry=await call('login',null,resetLogin);
  assert(retry.setup&&!retry.token);
  await call('password',retry.setup,{password:temp},400);
  await call('students',teacher,{op:'active',id:view.id,active:false});
  await call('login',null,resetLogin,401);
  await call('password',retry.setup,{password:crypto.randomUUID()},401);
  await call('students',teacher,{op:'active',id:view.id,active:true});
  const resumed=await call('login',null,resetLogin);
  const reset=await call('students',teacher,{op:'reset',id:view.id});
  await call('password',resumed.setup,{password:crypto.randomUUID()},401);
  await call('login',null,resetLogin,401);
  assert.equal((await call('students',teacher,issue(five,0))).created,false);
  await call('login',null,{login:username,password:initial},401);await sign(reset);
  await call('students',teacher,{op:'team',id:student.id,team:'A'});
  await call('home',a,null); // A no-op cannot revoke a signed-in student's access.
  const owner=await call('projects/new',a,upload(0)),path='projects/'+owner.id;
  assert.equal(await call(path+'/file',a),'STYKdata');
  await call(path+'/file',b,null,404);await call(path+'/history',g,null,404);
  await call(path+'/action',a,{op:'publish',base:1,value:true},403);
  // Private feedback is independent of submissions. The source and its notes
  // must not follow the copy into another student's scope.
  const comment={op:'comment',base:1,v:1,note:'Hold here.\nOne more frame.'};
  await call(path+'/action',a,comment,403);
  await call(path+'/action',teacher,comment);
  assert.equal((await call(path+'/notes',a))[0].body,comment.note);
  await call(path+'/notes',g,null,404);
  await call(path+'/action',teacher,{...comment,v:5},409);
  await call(path+'/action',teacher,{...comment,note:' '},400);
  const team=await call(path+'/action',a,{op:'copy',base:1,toTeam:true});
  assert.deepEqual(await call('projects/'+team.id+'/notes',g),[]);
  for(const token of [a,g]){
    await call('projects/'+team.id+'/action',token,{op:'archive',base:1,value:true},403);
    await call('projects/'+team.id+'/action',token,{op:'archive',base:1,value:false},403);
  }
  // Teachers can add students to a second team without exposing other rosters.
  const second={op:'create',name:'Studio Blu',members:[student.id,h.people.find(p=>p.login==='gamma').id]};
  await call('groups',a,second,403);
  const {revision}=await call('groups',teacher,second);
  await call('groups',teacher,second,409);
  await call('groups',teacher,{...second,name:'No',members:['missing']},400);
  assert.deepEqual((await call('home',g)).groups,[{name:'A'},{name:'Studio Blu'}]);
  assert.deepEqual((await call('home',b)).groups,[{name:'B'}]);
  const target='projects/new?team=Studio%20Blu';
  await call(target,b,upload(0),403);
  const studio='projects/'+(await call(target,g,upload(0,'first'))).id;
  assert.equal(await call(studio+'/file',a),'STYKfirst');
  await call(studio,a,upload(1,'second'));
  await call(studio,g,upload(1,'older'),409);
  await call(studio+'/action',teacher,{...comment,base:2,v:2});
  assert.equal((await call(studio+'/notes',g))[0].v,2);
  assert.equal(await call(studio+'/file',teacher),'STYKsecond');
  await call(path+'/action',b,{op:'copy',base:1,toTeam:second.name},404);
  const img=Object.assign(new Blob([Uint8Array.of(255,216,255,1,2,3,4,5,6,7,8,255,217)]),{v:2});
  await call(studio+'/preview?v=2',g,img,409);
  await call(studio+'/preview?v=2',a,img);
  await call(studio+'/preview?v=2',b,null,404);
  assert((await call('home',g)).projects.find(p=>studio.endsWith(p.id)).preview);
  const edits={...second,revision,op:'update',members:[student.id]};
  await call('groups',teacher,edits);
  await call('groups',teacher,edits,409);
  await call('home',g,null,401);
  g=await sign(mate);
  await call(studio+'/file',g,null,404);await call(studio+'/notes',g,null,404);
  await call(studio+'/preview?v=2',g,null,404);
  assert.equal(await call(studio+'/file',a),'STYKsecond');

  await call('projects/'+team.id+'/file',b,null,404);await call('projects/'+team.id,g,upload(1,'team'));
  await call(path+'/action',a,{op:'submit',base:1});
  await call(path,a,upload(1,'next'));await call(path,a,upload(1,'stale'),409);
  assert.equal(await call(path+'/file?v=1',teacher),'STYKdata');
  const review={op:'review',base:1,submitted:1,note:'Nice work.\nHold the pose.'};
  await call(path+'/action',teacher,review); // New autosave, same submission.
  await call(path+'/action',teacher,{...review,note:'A'.repeat(401)},400);
  await call(path+'/action',teacher,{...review,note:'No\u0000control'},400);
  await call(path+'/action',teacher,{...review,submitted:2},409);
  await call(path+'/action',a,{...review,base:2},403);
  assert.equal((await call('home',a)).projects.find(p=>p.id===owner.id).note,review.note);
  await call(path+'/action',a,{op:'submit',base:2});
  await call(path+'/action',teacher,review,409);
  assert.equal((await call('home',a)).projects.find(p=>p.id===owner.id).note,null);
  const history=await call(path+'/history',a);assert.equal(history.length,2);
  await call(path+'/action',teacher,{op:'restore',base:2,v:1});
  assert.equal(await call(path+'/file',a),'STYKdata');
  await call(path+'/action',a,{op:'archive',base:3,value:true},403);
  await call(path+'/action',teacher,{op:'archive',base:3,value:true});await call(path+'/file',a,null,404);
  assert(!(await call('home',a)).projects.some(p=>p.id===owner.id));
  await call(path+'/action',a,{op:'archive',base:3,value:false},404);
  await call(path+'/action',teacher,{op:'archive',base:3,value:false});
  const m=await call('projects/new',teacher,upload(0,'lesson')),model='projects/'+m.id;
  await call(model+'/file',b,null,404);
  await call(model+'/action',teacher,{op:'publish',base:1,value:true});
  await call(model,b,upload(1,'bad!'),403);
  const copy=await call(model+'/action',b,{op:'copy',base:1});
  assert.equal((await call(model+'/action',b,{op:'copy',base:1})).id,copy.id);
  await call('projects/'+copy.id+'/action',teacher,{op:'archive',base:1,value:true});
  const replacement=await call(model+'/action',b,{op:'copy',base:1});
  assert.notEqual(copy.id,replacement.id);
  await call('projects/'+copy.id+'/action',teacher,{op:'archive',base:1,value:false});
  assert.equal((await call(model+'/action',b,{op:'copy',base:1})).id,replacement.id);
  await call(model+'/action',teacher,{op:'publish',base:1,value:false});
  await call(model+'/file',b,null,404);
  assert.equal(await call('projects/'+copy.id+'/file',b),'STYKlesson');
  // Removing someone from a group also removes access to the shared copy
  // they originally made. Their personal source is still available.
  await call('students',teacher,{op:'team',id:student.id,team:'C'});
  await call('home',a,null,401);
  const moved=await sign(one);
  await call('projects/'+team.id+'/file',moved,null,404);
  assert(!(await call('home',moved)).projects.some(p=>p.id===team.id));
  assert.equal(await call(path+'/file',moved),'STYKdata');
  assert.equal(await call('projects/'+team.id+'/file',g),'STYKteam');
  await call('students',teacher,{op:'reset',id:student.id});
  await call('home',moved,null,401);
  await call('home',a,null,401);await call('login',null,{login:'alpha',password:one.generated},401);
  await call('students',teacher,{op:'active',id:h.people.find(p=>p.login==='beta').id,active:false});
  await call('home',b,null,401);
  // Student retirement owns only personal files and must not strand group
  // projects, delete their shared bytes, or sign out a different student.
  const who='studente15',record=(await call('home',teacher)).people.find(u=>u.login===who);
  const id=record.id,pupil={login:who,generated:who+'password'};
  const manage=(op,fields={})=>call('students',teacher,{op,id,...fields});
  await manage('team',{team:'A'});
  let active=await sign(pupil);
  const privateFile=await call('projects/new',active,upload(0,'kept via team copy'));
  const personal='projects/'+privateFile.id;
  const collaborative=await call(personal+'/action',active,{op:'copy',base:1,toTeam:'A'});
  const together='projects/'+collaborative.id;
  await call(together+'/action',teacher,comment);
  await call(personal,active,upload(1,'private revision'));
  await call(personal+'/action',teacher,{...comment,base:2,v:2});
  await call(personal+'/preview?v=2',active,img);
  await call('students',active,{op:'active',id,active:false},403);
  await manage('active',{active:false});
  await call('home',active,null,401);
  await call('login',null,{login:who,password:secrets.get(pupil)},401);
  assert.equal(await call(personal+'/file',teacher),'STYKprivate revision');
  await manage('active',{active:true});
  await call('home',active,null,401);
  active=await sign(pupil);
  assert.equal((await call(personal+'/history',active)).length,2);
  const snapshot=await manage('deletionPreview');
  assert.deepEqual([snapshot.files,snapshot.versions,snapshot.notes,snapshot.groups,snapshot.retained],[1,2,1,1,1]);
  await call('students',teacher,{op:'deletionPreview',id:(await call('home',teacher)).user.id},404);
  const remove={op:'delete',id,preview:snapshot,confirm:who};
  for(const op of ['deletionPreview','delete','cleanup'])await call('students',active,{...remove,op},403);
  await call('students',teacher,{...remove,confirm:'wrong'},400);
  const trashed=await call('projects/new',active,upload(0,'old private animation'));
  await call('projects/'+trashed.id+'/action',teacher,{op:'archive',base:1,value:true});
  await call('students',teacher,remove,409);
  assert.equal(await call(personal+'/file',active),'STYKprivate revision');
  remove.preview=await manage('deletionPreview');
  assert.deepEqual([remove.preview.files,remove.preview.versions],[2,3]);
  const db=fixture.db,sql=(query,...args)=>db.prepare(query).bind(...args);
  const keyOf=async(project,v)=>(await sql('SELECT key FROM versions WHERE project=? AND v=?',project,v).first()).key;
  const kept=await keyOf(privateFile.id,1),gone=await keyOf(privateFile.id,2),old=await keyOf(trashed.id,1);
  assert(kept===await keyOf(collaborative.id,1));
  assert(await fixture.bucket.head(gone)&&await fixture.bucket.head(old));
  const result=await call('students',teacher,remove);
  assert(!result.completed&&result.remaining===2);
  await call('home',active,null,401);
  await call('login',null,{login:who,password:secrets.get(pupil)},401);
  await call(personal+'/file',teacher,null,404);
  await call('students',teacher,issue(five,4),409);
  await call('students',teacher,{op:'create',login:who,label:'Impossible'},409);
  const afterDelete=await call('home',teacher);
  assert(!afterDelete.people.some(u=>u.id===id));
  assert(!JSON.stringify(afterDelete.groups).includes(id));
  assert.deepEqual(afterDelete.pendingDeletes,[{id,remaining:2}]);
  for(const [table,column] of [['accounts','id'],['sessions','uid'],['temporary_logins','uid'],['password_setups','uid'],['versions','writer'],['projects','owner']])
    assert(!await sql('SELECT 1 FROM '+table+' WHERE '+column+'=?',id).first());
  for(const table of ['versions','file_previews','file_notes'])assert(!await sql('SELECT 1 FROM '+table+' WHERE project=?',privateFile.id).first());
  const peerHome=await call('home',g);
  assert(!('pendingDeletes' in peerHome));
  const retained=peerHome.projects.find(p=>p.id===collaborative.id);
  assert.equal(retained.author,'—');assert.equal(retained.editor,'—');
  assert.equal(await call(together+'/file',g),'STYKkept via team copy');
  assert.equal((await call(together+'/notes',g))[0].body,comment.note);
  await call(together,g,upload(1,'still in the group'));
  // Simulate a bucket failure at the actual outbox boundary. No live binding
  // or test-only HTTP route: replay using the same D1 job and real local R2.
  const {job}=await sql('SELECT job FROM student_deletions WHERE id=?',id).first();
  const all=async(q,...args)=>(await sql(q,...args).all()).results;
  const unavailable={async delete(){throw Error('interrupted');}};
  await assert.rejects(drain({job,db,bucket:unavailable,sql,all}),/interrupted/);
  assert.deepEqual(await call('students',teacher,remove),result);
  assert(await fixture.bucket.head(gone));
  const done=await manage('cleanup');assert(done.completed&&done.remaining===0);
  assert.deepEqual(await manage('cleanup'),done);
  assert.deepEqual(await call('students',teacher,remove),done);
  assert.equal((await call('home',teacher)).pendingDeletes.length,0);
  assert(!await fixture.bucket.head(gone)&&!await fixture.bucket.head(old));
  assert(await fixture.bucket.head(kept));
  assert(await sql('SELECT 1 FROM object_reservations WHERE key=?',kept).first());
  assert(!await sql('SELECT 1 FROM object_reservations WHERE key IN (?,?)',gone,old).first());
  assert.equal(await call(together+'/file?v=1',g),'STYKkept via team copy');
  assert.equal(await call(together+'/file',g),'STYKstill in the group');
  // A manually assigned high number remains retired, even with no files.
  await make('Studente48');
  const manual=(await call('home',teacher)).people.find(u=>u.login==='studente48');
  const preview=await call('students',teacher,{op:'deletionPreview',id:manual.id});
  assert((await call('students',teacher,{op:'delete',id:manual.id,confirm:manual.login,preview})).completed);
  assert.equal((await call('students',teacher,reserve(1))).first,49);
  // More than one metadata page, including ties on timestamp. A student's
  // scope remains restricted on every page; usage stays exact across writes.
  const ownerId=h.people.find(p=>p.login==='gamma').id;
  await fixture.db.prepare("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<202) INSERT INTO projects(id,name,owner,head,updated) SELECT printf('%036d',i),'Sample',?,1,5 FROM n").bind(ownerId).run();
  await fixture.db.prepare("INSERT INTO versions(project,v,key,bytes,writer,created) SELECT id,1,'fixture',20,owner,5 FROM projects WHERE name='Sample'").run();
  const first=await call('home',teacher),secondPage=await call('home?after='+encodeURIComponent(first.after),teacher);
  const documents=[...first.projects,...secondPage.projects];
  assert.equal(first.projects.length,200);assert.equal(secondPage.after,null);
  assert.equal(new Set(documents.filter(x=>x.name==='Sample').map(x=>x.id)).size,202);
  assert.equal(first.space.used,(await fixture.db.prepare('SELECT SUM(bytes) AS total FROM versions').first()).total);
  // Hard quotas apply before touching R2, including failed file validation.
  // Only isolated disposable counters are altered here. A confirmed rejection
  // releases reserved bytes, not the consumed request allowance.
  const meter=()=>sql('SELECT bytes,requests FROM object_budget WHERE id=1').first();
  const before=await meter();
  await call('projects/new',teacher,Object.assign(new Blob(['NOPEdata']),{v:0}),422);
  assert.deepEqual(await meter(),{bytes:before.bytes,requests:before.requests+2});
  await sql('UPDATE object_budget SET bytes=1073741824 WHERE id=1').run();
  await call('projects/new',teacher,upload(0),507);
  assert.deepEqual(await meter(),{bytes:1073741824,requests:before.requests+2});
  await sql('UPDATE object_budget SET bytes=?,requests=90000 WHERE id=1',before.bytes).run();
  await call('projects/new',teacher,upload(0),507);
  assert.equal(await call(together+'/file',g),'STYKstill in the group');
  assert.deepEqual(await meter(),{bytes:before.bytes,requests:90001});
  await sql('UPDATE object_budget SET requests=99999 WHERE id=1').run();
  await call('projects/new',teacher,upload(0),507);
  assert.equal(await call(together+'/file',g),'STYKstill in the group');
  await call(together+'/file',g,null,507);
  assert.deepEqual(await meter(),{bytes:before.bytes,requests:100000});
  assert((await call('home',teacher)).people.length);
  await call('logout',teacher,{});await call('home',teacher,null,401);
  console.log('PASS workerd + D1 + R2: teacher provisioning, role & group isolation, save, stale writer, review, recovery, publishing, first-login rotation, suspension, durable deletion, bounded storage/requests and revocation.');
} finally { await fixture.stop(); }
