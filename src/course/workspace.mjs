import {interfaceLocalization} from '../localization.mjs';
import {localizedText} from '../localization-bindings.mjs';
import {createCourseClient,CourseError} from './client.mjs';
import {courseSync} from './sync.mjs';
import {courseDialogs,el,field,hint,problem,stack,t} from './dialogs.mjs';
import {courseFiles} from './files.mjs';

// Nothing is sent, read from storage or scheduled until a person signs in.
export function createCourse(ctx){
  const api=createCourseClient(),dialogs=courseDialogs(ctx,()=>login(Boolean(api.user)),msg=>{
    if(!ctx.home.shown||!files.error(msg))ctx.toast(msg);
  });
  const {button,show,confirm,close}=dialogs;
  let home=null,name='',data=null,queued=false,needsRecovery=false,request=0;
  const teacher=()=>api.user?.role==='teacher';
  const sync=courseSync(ctx,api,changed);
  const files=courseFiles({ctx,api,dialogs,sync,model:()=>data,school:()=>name,refresh,open,openId,
    start,copyLocal,teacher,logout,checkRecovery,needsRecovery:()=>needsRecovery});
  async function refresh(){
    if(!api.user)return;
    const uid=api.user.id,seq=++request,result=await api.home();
    if(uid!==api.user?.id)throw new CourseError('expired');
    if(seq===request){data=result;api.user.label=result.user.label;sync.refreshFeedback(result.projects);changed();files.update();}
  }
  async function checkRecovery(){
    let pending;
    try{pending=await api.recovery();}
    catch{ctx.toast(t('failRead'));return;}
    if(!pending){needsRecovery=false;changed();files.update();return;}
    needsRecovery=true;files.update();
    show({heading:t('recovery'),description:t('recoverHint'),submit:'recovery',go:async()=>{
      const saved=await api.write(null,pending,t('recovered'));
      await api.clear();needsRecovery=false;await openId(saved);
    }});
  }
  async function signedIn(title,reconnect){
    name=title;close();if(!reconnect)files.reset();changed();
    if(reconnect&&sync.current()?.status==='expired')await sync.save();
    if(!reconnect)await checkRecovery();
    await refresh();
  }
  function choosePassword(ticket,reconnect){
    const next=field('newPassword','',128,'password'),again=field('again','',128,'password');
    const clear=()=>{next.input.value='';again.input.value='';};
    show({heading:t('choosePassword'),description:t('chooseHint'),submit:'setPassword',
      body:stack(next.node,again.node),clean:clear,go:async()=>{
        if(next.value!==again.value){clear();throw new CourseError('passwordMismatch');}
        const request=api.choosePassword(ticket,next.value,reconnect?api.user?.id:null);
        clear();await signedIn(await request,reconnect);
      }});
  }
  function login(reconnect=false){
    const who=field('username',api.user?.login||'',32),pass=field('secret','',128,'password');
    who.input.readOnly=reconnect;
    show({heading:t(reconnect?'login':'enter'),description:t(reconnect?'expired':'welcome'),submit:'login',
      body:stack(who.node,pass.node),clean:()=>{pass.input.value='';},go:async()=>{
        const pending=api.login(who.value.trim(),pass.value,reconnect?api.user?.id:null);
        pass.input.value='';
        const result=await pending;
        if(result.setup)return choosePassword(result.setup,reconnect);
        await signedIn(result,reconnect);
      }});
  }
  async function finishLogout(local){
    if(local)await sync.signOut(true);
    else try{await sync.signOut();}
    catch{status(true);return;}
    ctx.clearPrivateState();
    close();data=null;name='';needsRecovery=false;files.reset();++request;
    const done=api.logout();
    changed();ctx.home.show();
    await done;
  }
  function logout(){
    confirm('logout',t('leave'),t('leaveHint'),()=>finishLogout(false));
  }
  async function openId(ref){
    await refresh();
    const p=data.projects.find(item=>item.id===ref.id);
    if(!p)throw new CourseError('missing');
    await open(p);
  }
  async function open(p){
    if(needsRecovery)return checkRecovery();
    if(!await sync.flush())return status(true);
    if(p.shared){
      const existing=data.projects.find(item=>!item.archived&&item.owner===api.user.id&&item.source===p.id);
      if(existing)return open(existing);
      return openId(await api.action(p,'copy'));
    }
    if(teacher()&&p.owner!==api.user.id){
      return openId(await api.action(p,'copy',{v:p.submitted||p.head,name:p.name.slice(0,68)+' · '+p.author.slice(0,22)}));
    }
    close();files.clearPanel();await sync.open(p);
  }
  async function start(label,team,shape){
    if(needsRecovery)return checkRecovery();
    if(!await sync.flush())return status(true);
    if(!await ctx.home.newAnimation(shape))return;
    ctx.editor.name=label;ctx.editor.dirty=true;
    sync.bind({id:'',head:0,owner:api.user.id,team,name:label,submitted:null,note:null,source:null});
    files.clearPanel();ctx.home.hide();ctx.updateTitle();
    await sync.save();
  }
  async function copyLocal(){
    if(needsRecovery)return checkRecovery();
    const label=ctx.editor.name.slice(0,96).trim()||t('newName');
    const copy=await sync.copyLocal(label,'');
    await openId(copy);ctx.toast(t('saved')+' · '+t('files'));
  }
  async function submit(){
    const p=sync.current();
    ctx.finishCurrentEdit();
    if(!await sync.flush()||sync.current()!==p)return status(true);
    await api.action(p,'submit');
    p.submitted=p.head;p.note=null;changed();close();ctx.toast(t('submittedHint'));
  }
  const problemStates=p=>!['saved','saving','pending'].includes(p.status);
  const label=p=>t(problemStates(p)&&!['offline','conflict'].includes(p.status)?'notSaved':p.status);
  async function status(blocked=false){
    const p=sync.current();
    if(!p){ctx.toast(t('leaveBlocked'));return;}
    if(!blocked&&!problemStates(p)){
      if(!await sync.flush()||sync.current()!==p)return status(true);
      ctx.home.show();files.focus(p);return;
    }
    const actions=stack();
    actions.append(hint(p.status==='offline'?t('reconnect'):problem(p.status)),
        hint(t(p.sealed?'sealed':'unsealed')));
    if(p.status==='expired')actions.append(button('login',()=>login(true),'primary'));
    else if(p.status!=='conflict')actions.append(button('retry',async()=>{
      if(await sync.save())close();else status(true);
    },'primary'));
    if(['conflict','denied','missing'].includes(p.status))actions.append(button('fork',()=>
      confirm('fork',p.name,t('forkHint'),async()=>{
        if(await sync.save(false,true)){close();await refresh();}else status(true);
      },()=>status(true)),'primary'));
    actions.append(button('download',()=>confirm('download',p.name,t('downloadHint'),async()=>{
      await sync.save(true);close();
    },()=>status(blocked))));
    if(ctx.editor.dirty)actions.append(button('leaveDraft',()=>
      confirm('leaveDraft',t('leave'),t('draftHint'),()=>finishLogout(true),()=>status(true)),'outline'));
    show({heading:blocked?t('notSaved'):name,description:blocked?t('leaveBlocked'):api.user.label,body:actions});
  }
  function changed(){
    if(queued)return;
    queued=true;
    queueMicrotask(()=>{
      queued=false;stage();
      if(home&&ctx.home.shown)mount(home);
    });
  }
  function stage(){
    const slot=document.querySelector('[data-slot="stage-end"]');
    slot?.querySelector('.course-stage')?.remove();
    for(const tab of document.querySelectorAll('.project-tab[data-project]')){
      tab.toggleAttribute('data-course-tab',sync.owns(tab.dataset.project));
    }
    if(!api.user||!slot)return;
    const group=el('div','course-stage'),p=sync.current();
    if(p){
      const icon=problemStates(p)?'warning':p.status==='saved'?'check':'clock';
      const badge=button(problemStates(p)&&!['offline','conflict'].includes(p.status)?'notSaved':p.status,()=>status(),'ghost',icon);
      if(p.status==='saved'&&p.incoming)badge.querySelector('.ui-label').textContent=t('openAgain');
      if(p.team)badge.prepend(el('span','cd-destination',p.team+' · '));
      badge.title=[name,p.team||api.user.label,p.incoming?t('incoming'):label(p)].join(' · ');
      badge.setAttribute('aria-label',badge.title);
      badge.classList.add('course-status');badge.toggleAttribute('data-problem',problemStates(p));
      group.append(badge);
      if(!teacher()&&(p.source||p.submitted)){
        const sent=p.submitted===p.head&&!ctx.editor.dirty;
        const send=button(sent?'submitted':p.submitted?'update':'submit',sent?()=>status():submit,sent?'ghost':'primary',sent?'check-circle':'clipboard');
        send.classList.add('course-submit');group.append(send);
      }
      if(p.note||p.lastNote||teacher())group.append(button('fileNotes',()=>status(),'ghost','message'));
    }else {
      group.append(button('copyPersonal',copyLocal,'outline','folder'));
    }
    group.append(button('logout',logout,'ghost','person'));
    for(const item of group.children){
      item.dataset.size='sm';
      if(!item.title){item.title=item.textContent;item.setAttribute('aria-label',item.title);}
    }
    slot.prepend(group);
  }
  function mount(root){
    home=root;
    const head=root.querySelector('.home-head'),start=root.querySelector('.home-start');
    if(!head||!start)return;
    head.querySelector('[data-course]')?.remove();
    const entry=button(api.user?'returnFiles':'enter',api.user?()=>files.show():()=>login(),'ghost',api.user?'arrow-left':'book');
    head.insertBefore(entry,head.querySelector('.home-continue'));
    const local=root.querySelector('.home-projects');
    if(local&&(api.user||local.hasAttribute('data-in-course'))){
      local.toggleAttribute('data-in-course',Boolean(api.user));
      const heading=local.querySelector('.home-section-title');
      if(heading)localizedText(heading,api.user?'course.local':'home.projects.title');
      const webHint=local.querySelector(':scope > .home-empty .ui-empty-text');
      if(webHint&&!local.querySelector('.home-projects-head'))localizedText(webHint,api.user?'course.localHint':'home.projects.webText');
    }
    if(api.user)files.mount(root);
  }
  ctx.projects.tabs.addEventListener('change',e=>{
    if(api.user&&e.detail.kind!=='update')changed();
  });
  interfaceLocalization.subscribe(()=>{changed();files.update();});
  return {...sync,mount,leave:files.leave,onHome(){
    if(!api.user)return;
    // Refresh on entry, not on each edit or each render of the local list.
    void refresh().catch(error=>{
      if(!api.user||!ctx.home.shown)return;
      if(error.code==='expired')login(true);else files.error(problem(error.code));
    });
  }};
}
