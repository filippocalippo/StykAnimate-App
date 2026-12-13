// An inert client until explicit sign-in. No cookies, persisted tokens, URL
// credentials or public signup. Only native project blobs cross this seam.
export class CourseError extends Error {
  constructor(code) {super(code);this.code=code;}
}
const asBytes = value => Uint8Array.from(atob(value.replaceAll('-','+').replaceAll('_','/')),c=>c.charCodeAt(0));
export function createCourseClient() {
  let token='', key=null, user=null;
  async function request(path,{method='GET',body,binary=false,headers={},signal}={}) {
    const h=new Headers(headers);
    if(token&&!h.has('Authorization'))h.set('Authorization','Bearer '+token);
    if(body instanceof Blob)h.set('Content-Type','application/octet-stream');
    else if(body!==undefined){h.set('Content-Type','application/json');body=JSON.stringify(body);}
    const timer=AbortSignal.timeout(binary||body instanceof Blob?60000:12000);
    try {
      const result=await fetch('/courses/v1/'+path,{method,headers:h,body,redirect:'error',cache:'no-store',
        credentials:'omit',referrerPolicy:'no-referrer',signal:signal?AbortSignal.any([signal,timer]):timer});
      if(!result.ok)throw new CourseError((await result.json().catch(()=>({}))).error||(result.status===404?'unconfigured':'service'));
      if(binary==='jpeg'){
        if(!result.headers.get('Content-Type')?.startsWith('image/jpeg'))throw new CourseError('format');
        const blob=await result.blob();
        if(blob.size>49152)throw new CourseError('format');
        return blob;
      }
      if(binary){
        if(!result.headers.get('Content-Type')?.startsWith('application/octet-stream'))throw new CourseError('format');
        const blob=await result.blob();
        if(blob.size>33554432||await blob.slice(0,4).text()!=='STYK')throw new CourseError('format');
        return blob;
      }
      if(!result.headers.get('Content-Type')?.startsWith('application/json'))throw new CourseError('unconfigured');
      return await result.json();
    } catch(e) {if(e instanceof CourseError)throw e;throw new CourseError('offline');}
  }
  const forget=()=>{token='';user=null;key=null;};
  async function begin(r,expectedID){
    if(expectedID&&r.user.id!==expectedID)throw new CourseError('invalidLogin');
    key=await crypto.subtle.importKey('raw',asBytes(r.recoveryKey),'AES-GCM',false,['encrypt','decrypt']);
    token=r.token;user=r.user;return r.title;
  }
  return {
    get user(){return user;},
    async login(login,password,expectedID=null){
      // Verify this origin actually has the optional classroom service before
      // sending a password (static builds may serve an HTML fallback here).
      if(!expectedID){
        if(!globalThis.isSecureContext)throw new CourseError('unconfigured');
        const config=await request('status');
        if(config?.service!=='styk-course-v1')throw new CourseError('unconfigured');
      }
      const r=await request('login',{method:'POST',body:{login,password}});
      if(r.setup){
        if(expectedID&&r.uid!==expectedID)throw new CourseError('invalidLogin');
        return {setup:r.setup};
      }
      return begin(r,expectedID);
    },
    async choosePassword(ticket,password,expectedID){
      const r=await request('password',{method:'POST',headers:{Authorization:'Bearer '+ticket},body:{password}});
      return begin(r,expectedID);
    },
    async logout(){
      const done=request('logout',{method:'POST',body:{}}).catch(()=>null);
      forget();await done;
    },
    forget,
    async home(){
      const owner=user,home=await request('home');
      if(home.people){
        // Keep the teacher's batch in classroom order (2 before 10), even
        // after a refresh, while preserving alphabetical display names.
        const names=new Intl.Collator(undefined,{numeric:true,sensitivity:'base'});
        home.people.sort((a,b)=>names.compare(a.label,b.label)||names.compare(a.login,b.login));
      }
      if(!home.after)return home;
      const files=new Map(home.projects.map(p=>[p.id,p]));
      let next=home.after;
      while(next){
        if(user!==owner)throw new CourseError('expired');
        const page=await request('home?after='+encodeURIComponent(next));
        for(const row of page.projects)files.set(row.id,row);
        if(next===page.after)throw new CourseError('service');
        next=page.after;
      }
      return {...home,projects:[...files.values()],after:null};
    },
    profile:label=>request('profile',{method:'POST',body:{label}}),
    groups:body=>request('groups',{method:'POST',body}),
    notes:p=>request('projects/'+p.id+'/notes'),
    preview:(p,signal)=>request('projects/'+p.id+'/preview?v='+p.head,{binary:'jpeg',signal}),
    savePreview:(p,body)=>request('projects/'+p.id+'/preview?v='+p.head,{method:'PUT',body}),
    students:body=>request('students',{method:'POST',body}),
    action:(p,op,rest={})=>request('projects/'+p.id+'/action',{method:'POST',body:{op,base:p.head,...rest}}),
    history:p=>request('projects/'+p.id+'/history'),
    read:p=>request('projects/'+p.id+'/file?v='+p.head,{binary:true}),
    write:(p,blob,name,team='')=>request('projects/'+(p?.id||'new')+(!p?.id&&team?'?team='+encodeURIComponent(team):''),{method:'PUT',body:blob,headers:{
      'X-Course-Version':String(p?.head||0),'X-Course-Name':encodeURIComponent(name.slice(0,96))}}),
    // Only failed saves reach this store. The decryption key is re-issued on
    // successful login for the same account, not retained with the ciphertext.
    async preserve(p,blob){
      const iv=crypto.getRandomValues(new Uint8Array(12)), uid=user.id, cipherKey=key;
      const cipher=await crypto.subtle.encrypt({name:'AES-GCM',iv},cipherKey,await blob.arrayBuffer());
      await draft(uid,'put',{iv,cipher,id:p.id,base:p.head});
    },
    async recovery(){
      const entry=await draft(user.id,'get');
      if(!entry)return null;
      const data=await crypto.subtle.decrypt({name:'AES-GCM',iv:entry.iv},key,entry.cipher);
      return new Blob([data],{type:'application/octet-stream'});
    },
    clear:()=>draft(user.id,'delete'),
  };
}

// Desktop intentionally discards IndexedDB (its undo scratch area) on every
// launch. Use the private origin's filesystem there, with an atomic close;
// it contains only an account UUID, nonce and authenticated ciphertext.
async function desktopDraft(uid,mode,value){
  const root=await navigator.storage.getDirectory();
  const name='course-'+uid+'.sealed';
  try{
    if(mode==='delete'){await root.removeEntry(name);return;}
    const file=await root.getFileHandle(name,{create:mode==='put'});
    if(mode==='get'){
      const blob=await file.getFile();
      if(blob.size<28)return null;
      const bytes=await blob.arrayBuffer();
      return {iv:new Uint8Array(bytes,0,12),cipher:bytes.slice(12)};
    }
    const writer=await file.createWritable();
    try {await writer.write(new Blob([value.iv,value.cipher]));await writer.close();}
    catch(error){await writer.abort().catch(()=>{});throw error;}
  }catch(error){if(error.name==='NotFoundError'&&mode!=='put')return null;throw error;}
}
function draft(uid,mode,value){
  if(location.protocol==='styk-app:')return desktopDraft(uid,mode,value);
  return new Promise((resolve,reject)=>{
    const open=indexedDB.open('styk-private-course-v1',1);
    open.onupgradeneeded=()=>open.result.createObjectStore('sealed');
    open.onerror=()=>reject(open.error);
    open.onsuccess=()=>{
      const db=open.result, transaction=db.transaction('sealed',mode==='get'?'readonly':'readwrite');
      const store=transaction.objectStore('sealed');
      const req=mode==='put'?store.put(value,uid):store[mode](uid);
      transaction.oncomplete=()=>{db.close();resolve(req.result);};
      transaction.onabort=()=>{db.close();reject(transaction.error);};
    };
  });
}
