import {CourseError} from './client.mjs';

// A binding belongs to a tab, not a document name or a shared "Save" target.
// Published templates and another student's work are never opened for writing.
export function courseSync(ctx,api,changed) {
  const {projects,editor,state}=ctx, tabs=projects.tabs, bindings=new Map();
  let activeWrite=null,timer=null,due=0,sealedClose=null;
  const verifiedClose=()=>Boolean(sealedClose?.same());
  const owns=(id=tabs.activeId)=>bindings.has(id);
  const current=()=>bindings.get(tabs.activeId);
  const cancel=()=>{clearTimeout(timer);timer=null;due=0;};
  const release=id=>{bindings.delete(id);if(id===tabs.activeId)cancel();changed();};
  // Preview images are best effort and never block, acknowledge or cause a save.
  // The tabs renderer owns the bitmap; only capture the currently saved revision.
  function picture(id,bitmap){
    const p=bindings.get(id);
    if(!p||id!==tabs.activeId||editor.dirty||p.status!=='saved'||p.preview||!p.head||p.incoming)return;
    const target={id:p.id,head:p.head},uid=api.user.id;
    p.preview=true;
    const tile=document.createElement('canvas'),scale=Math.min(1,256/bitmap.width,160/bitmap.height);
    tile.width=Math.max(1,Math.round(bitmap.width*scale));tile.height=Math.max(1,Math.round(bitmap.height*scale));
    const surface=tile.getContext('2d');
    if(!surface)return;
    surface.fillStyle='white';surface.fillRect(0,0,tile.width,tile.height);
    surface.drawImage(bitmap,0,0,tile.width,tile.height);
    tile.toBlob(blob=>{
      if(!blob||blob.size>49152||target.head!==p.head||uid!==api.user?.id||bindings.get(id)!==p)return;
      void api.savePreview(target,blob).catch(()=>{p.preview=false;});
    },'image/jpeg',0.85);
  }
  function queuePicture(p){
    setTimeout(()=>{if(p===current()&&!p.preview&&!editor.dirty)void ctx.requestPicture();},120);
  }
  function bind(p){
    clearTimeout(state.recoveryTimer);state.recoveryTimer=null;
    tabs.active.blank=false;
    bindings.set(tabs.activeId,{...p,status:editor.dirty?'pending':'saved'});
    changed();if(editor.dirty)schedule();else queuePicture(current());
  }
  // The Home refresh can bring in teacher feedback while the student still
  // has the tab open. Never move a local save base forward from metadata.
  function refreshFeedback(projects){
    const open=new Map([...bindings.entries()].map(([key,item])=>[item.id,{key,item}]));
    for(const remote of projects){
      const entry=open.get(remote.id);
      if(!entry)continue;
      const {key,item:local}=entry;
      if(remote.head<local.head)continue;
      local.incoming=remote.head>local.head;
      if(local.name!==remote.name){
        local.name=remote.name;
        const tab=tabs.get(key);
        if(key===tabs.activeId){editor.name=remote.name;ctx.updateTitle();}
        else if(tab?.session){tab.session.name=remote.name;tabs.update(key,{name:remote.name});}
      }
      if(local.incoming||remote.submitted<local.submitted)continue;
      local.note=remote.note;local.submitted=remote.submitted;local.lastNote=remote.lastNote;
    }
  }
  async function snapshot(){
    const tab=tabs.activeId,report=editor.report,epoch=ctx.epoch();
    const blob=await ctx.exportBlob();
    if(!(blob instanceof Blob)||blob.size<8)throw new CourseError('format');
    const same=()=>tab===tabs.activeId&&report===editor.report&&epoch===ctx.epoch();
    if(!same())throw new CourseError('changed');
    return {blob,same};
  }
  function schedule(){
    const p=current();
    if(!p||!editor.dirty)return;
    if(p.sealed&&p.sealedEpoch!==ctx.epoch())p.sealed=false;
    if(p.status==='conflict'||p.status==='expired')return;
    if(!activeWrite&&p.status!=='pending'){p.status='pending';changed();}
    if(!due)due=Date.now()+15000;
    clearTimeout(timer);
    timer=setTimeout(async()=>{
      if(current()!==p){cancel();return;}
      if(ctx.busy()||activeWrite){due=0;schedule();return;}
      if(editor.dirty)await save();
    },Math.max(500,Math.min(2600,due-Date.now())));
  }
  async function flush(){
    if(activeWrite)await activeWrite;
    if(!owns()||!editor.dirty||verifiedClose())return true;
    if(current().status==='conflict'||current().status==='expired')return false;
    return save();
  }
  async function downloadCopy(){
    const {blob}=await snapshot();
    await ctx.saveBlob(blob,editor.name+'.styk');
    // A browser download cannot acknowledge durable storage. Keep the edit dirty.
    return false;
  }
  function save(saveAs=false,fork=false){
    if(activeWrite)return activeWrite;
    const p=current();if(!p)return Promise.resolve(false);
    if(saveAs)return downloadCopy();
    if(!fork&&p.status==='conflict')return Promise.resolve(false);
    if(!editor.dirty&&!fork)return Promise.resolve(true);
    cancel();
    p.status='saving';changed();
    activeWrite=write(p,fork).finally(()=>{activeWrite=null;changed();});
    return activeWrite;
  }
  async function write(p,fork){
    let capture;
    try {
      capture=await snapshot();
      if(capture.blob.size>33554432)throw new CourseError('size');
      const name=fork?(p.name.slice(0,83)+' · 2'):p.name;
      const result=await api.write(fork?null:p,capture.blob,name,fork?'':p.team);
      if(current()!==p)return false;
      if(fork){editor.name=name;Object.assign(p,{lastNote:null,name,owner:api.user.id,team:'',submitted:null,note:null,source:null});}
      Object.assign(p,result,{incoming:false,preview:false,updated:Date.now(),bytes:capture.blob.size});
      if(p.draft){await api.clear().catch(()=>{});p.sealed=p.draft=false;}
      if(capture.same()&&!editor._movieclipScopes?.length){
        editor.markSaved();p.status='saved';ctx.updateTitle();queuePicture(p);return true;
      }
      // A newer change landed while uploading, or the student is editing a
      // movieclip sub-scope. Acknowledge only what was actually sent.
      p.status='pending';
      if(!editor._movieclipScopes?.length)schedule();
      return false;
    } catch(error) {
      if(current()!==p)return false;
      if(!capture&&(error.name==='AbortError'||error.code==='changed'||ctx.busy())){
        p.status='pending';schedule();return false;
      }
      const code=error.code||'service';
      p.status=typeof code==='string'?code:'service';
      if(capture?.same()){
        try {await api.preserve(p,capture.blob);
          p.draft=true;p.sealed=capture.same();p.sealedEpoch=ctx.epoch();}
        catch {p.sealed=false;}
      }
      if(capture&&!capture.same()&&p.status!=='conflict'&&p.status!=='expired')schedule();
      return false;
    }
  }
  let importing=false;
  async function open(p){
    importing=true;
    try{return await openTab(p);}finally{importing=false;}
  }
  async function openTab(p){
    const parked=tabs.items.find(item=>bindings.get(item.id)?.id===p.id);
    if(parked&&bindings.get(parked.id).head!==p.head){
      // A team member saved meanwhile. Never import over an unconfirmed draft.
      if(!await closeSaved(p.id))throw new CourseError('pending');
      // Closing may have flushed a newer local edit. Re-read the current head.
      const next=(await api.home()).projects.find(remote=>remote.id===p.id);
      if(!next||next.archived||next.shared)throw new CourseError('missing');
      return openTab(next);
    }
    if(parked){
      if(!await projects.activate(parked.id))throw new CourseError('pending');
      ctx.home.hide();changed();return;
    }
    const blob=await api.read(p);
    const before=editor.report;
    const result=await ctx.importFiles([new File([blob],p.name.replace(/[\\/:*?"<>|]/g,'_')+'.styk',{type:'application/octet-stream'})]);
    if(result===false||editor.report===before)throw new CourseError('openFailed');
    bind(p);
    ctx.home.hide();
  }
  async function copyLocal(name,team){
    ctx.finishCurrentEdit();
    if(owns())throw new CourseError('invalid');
    const capture=await snapshot();
    return api.write(null,capture.blob,name,team);
  }
  async function closeSaved(project){
    const entry=[...bindings].find(([,p])=>p.id===project);
    if(!entry)return true;
    if(!await flush())return false;
    return projects.close(entry[0]);
  }
  async function signOut(local=false){
    ctx.finishCurrentEdit();
    if(local&&owns()&&editor.dirty){
      if(activeWrite)await activeWrite;
      cancel();
      const id=tabs.activeId,capture=await snapshot();
      if(capture.blob.size>33554432)throw new CourseError('size');
      await api.preserve(current(),capture.blob);
      const check=await api.recovery();
      if(!check||check.size!==capture.blob.size||!capture.same())throw new CourseError('changed');
      // Bypass the generic local save dialog only for this exact revision,
      // only while closing this one tab after explicit user confirmation.
      sealedClose=capture;
      try{if(!await projects.close(id))throw new CourseError('pending');}
      finally{sealedClose=null;}
    }
    if(!await flush())throw new CourseError('pending');
    for(const id of [...bindings.keys()]){
      if(!tabs.get(id)){bindings.delete(id);continue;}
      if(!await projects.close(id))throw new CourseError('pending');
    }
    cancel();bindings.clear();
  }
  window.addEventListener('online',()=>{if(current()?.status==='offline'&&editor.dirty)schedule();});
  return {current,owns,bind,picture,refreshFeedback,open,opening:()=>importing,flush,save,copyLocal,schedule,release,signOut,closeSaved,verifiedClose,
    isOpen:id=>[...bindings.values()].some(p=>p.id===id)};
}
