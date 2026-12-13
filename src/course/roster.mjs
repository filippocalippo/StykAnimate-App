// Classroom controls sit beside the same file list as the teacher's work.
// Passwords live only in their field or in an explicitly dismissed receipt.
import {el,field,hint,row,t,title} from './dialogs.mjs';
import {CourseError} from './client.mjs';

export function courseRoster(ui){
  const {api,model,button,pane,navigate,refresh,search,select,close,notify}=ui;
  const teams=uid=>model().groups.filter(g=>g.members.includes(uid)).map(g=>g.name);
  const initials=name=>name.split(/\s+/).slice(0,2).map(s=>s[0]).join('').toLocaleUpperCase();

  function member(item){
    const tag=el('span','cd-avatar',initials(item.label));
    return row(tag,title(item.label,'@'+item.login),!item.active?hint(t('suspended')):item.temporary?hint(t('awaitingChoice')):null);
  }
  function list(target,query){
    for(const job of model().pendingDeletes||[]){
      const banner=el('div','cd-cleanup',t('cleanupPending')+' · '+job.remaining,
        button('finishCleanup',()=>cleanup(job),'outline'));
      banner.setAttribute('role','status');target.append(banner);
    }
    const people=model().people.filter(u=>[u.label,u.login,...teams(u.id)].join(' ').toLocaleLowerCase().includes(query));
    if(!people.length){target.append(hint(t(query?'noResults':'emptyRoster')));return;}
    const table=el('section','cd-students');
    for(const user of people){
      const team=el('span','cd-at',teams(user.id).join(' · ')||t('noGroup'));
      const edit=button('more',()=>student(user));
      edit.className='cd-student';edit.dataset.account=user.login;
      edit.replaceChildren(member(user),team);
      table.append(row(edit,button('reset',()=>account(user),'ghost'),
        button('seeWork',()=>navigate('allFiles','',user.id),'outline','folder')));
    }
    target.append(table);
  }
  function student(user){
    const controls=pane(t('studentView'));
    controls.append(member(user),hint(teams(user.id).join(' · ')||t('noGroup')),
      button('seeWork',()=>navigate('allFiles','',user.id),'outline','folder'),hint(t('memberHint')),
      button('reset',()=>account(user),'outline'));
    const key=user.active?'suspend':'resumeAccess',action=button(key,()=>{
      action.replaceWith(hint(t(user.active?'suspendHint':'resumeHint')),row(button('cancel',()=>student(user)),button('confirm',async()=>{
        await api.students({op:'active',id:user.id,active:!user.active});close();await refresh();
      },user.active?'danger':'primary')));
    });
    controls.append(action,button('deleteStudent',()=>retire(user),'danger'));
  }
  async function cleanup(job){
    // If the app closes or the bucket is unavailable, the next teacher Home
    // refresh exposes this job and can safely replay any interrupted batch.
    const teacher=api.user.id;
    let status=job;
    try{
      for(let page=0;!status.completed&&page<10&&api.user?.id===teacher;page++){
        const next=await api.students({op:'cleanup',id:job.id});
        if(!next.completed&&next.remaining>=status.remaining)break;
        status=next;
      }
    }catch(error){
      if(error.code==='expired')throw error;
    }
    if(api.user?.id!==teacher)return;
    const pending=!status.completed;
    notify(t(pending?'cleanupPending':'deleteDone'),pending);
    await refresh();
  }
  async function retire(user){
    const preview=await api.students({op:'deletionPreview',id:user.id});
    const content=pane(t('deleteStudent'));
    const counts=el('dl','cd-impact');
    for(const [key,n] of [['deletedFiles',preview.files],['deletedVersions',preview.versions],
      ['deletedNotes',preview.notes],['removedGroups',preview.groups],['retainedFiles',preview.retained]]){
      counts.append(el('dt','',t(key)),el('dd','',String(n)));
    }
    const typed=field('typeUsername','',32);
    const remove=button('confirmDelete',async()=>{
      if(typed.value!==preview.login)return;
      content.setAttribute('aria-busy','true');
      try{
        const job=await api.students({op:'delete',id:user.id,preview,confirm:typed.value});
        close();await cleanup(job);
      }finally{content.removeAttribute('aria-busy');}
    },'danger');
    const unlock=()=>{
      const locked=typed.value!==preview.login;
      remove.toggleAttribute('data-inactive',locked);
      remove.disabled=locked||content.hasAttribute('aria-busy');
    };
    typed.input.addEventListener('input',unlock);unlock();
    content.append(title(preview.label,'@'+preview.login),el('div','cd-retire',t('deleteAccountHint')),
      counts,hint(t('deletedScope')),typed.node,row(button('cancel',()=>student(user)),remove));
    typed.input.focus();
  }
  function account(existing){
    const content=pane(t(existing?'reset':'add'));
    const label=field('name','',48),login=field('username','',32),secret=field('temporary','',128,'password');
    const group=select('team',[['',t('noGroup')],...model().groups.map(g=>[g.name,g.name])]);
    if(existing)content.append(member(existing),hint(t('memberHint')));
    else content.append(hint(t('newStudentHint')),label.node,login.node);
    content.append(secret.node,hint(t('passwordHint')),hint(t('temporaryHint')));
    if(!existing&&model().groups.length)content.append(el('label','course-field',t('team'),group));
    const submit=button(existing?'reset':'make',async()=>{
      const payload=existing?{op:'reset',id:existing.id}:{op:'create',login:login.value.trim(),label:label.value.trim(),team:group.value};
      const entered=secret.value,response=api.students({...payload,password:entered});
      secret.input.value='';
      const result=await response;
      // Do not discard the only copy of a generated password if refresh fails.
      if(!content.isConnected)return;
      content.replaceChildren(title(t('username'),result.login));
      const code=el('code','course-once',result.generated||entered);
      content.append(code,button('selectTemporary',()=>{
        // Explicit selection only. Never write secrets to a shared OS clipboard automatically.
        const range=document.createRange(),selection=window.getSelection();
        range.selectNodeContents(code);selection.removeAllRanges();selection.addRange(range);
      }),hint(t('once')),button('confirm',close,'primary'));
      await refresh();
    },'primary');
    content.append(submit);
    (existing?secret:label).input.focus();
    content.addEventListener('keydown',e=>{if(e.key==='Enter'&&e.target.matches('input')){e.preventDefault();submit.click();}});
  }
  function profile(){
    const content=pane(t('profile'));
    const name=field('displayName',api.user.label,48);
    const save=button('save',async()=>{
      if(!name.value.trim())throw new CourseError('invalid');
      await api.profile(name.value.trim());await refresh();close();notify(t('nameSaved'));
    },'primary');
    content.append(title(t('username'),'@'+api.user.login),name.node,hint(t('profileHint')),save);
    name.input.select();
    name.input.addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();save.click();}});
  }
  function batch(){
    const content=pane(t('batch')),owner=api.user.id,id=crypto.randomUUID();
    const amount=field('batchAmount','10',2,'number'),progress=el('progress','cd-meter');
    amount.input.min='1';amount.input.max='50';amount.input.step='1';
    progress.hidden=true;progress.setAttribute('aria-label',t('batchProgress'));
    const info=hint(t('batchHint'));info.setAttribute('role','status');
    // Keep retries on the same reservation. No password crosses the network
    // during bulk creation or remains in the teacher's client.
    const done=new Set();let count,range;
    async function create(){
      if(!count){
        const n=amount.input.valueAsNumber;
        if(!Number.isInteger(n)||n<1||n>50)throw new CourseError('batchLimit');
        count=n;amount.input.disabled=true;progress.hidden=false;progress.max=count;
      }
      const showProgress=()=>{
        progress.value=done.size;info.textContent=t('batchProgress')+' '+done.size+' / '+count;
      };
      content.setAttribute('aria-busy','true');showProgress();
      try{
        range??=await api.students({op:'batch',batch:id,count});
        const remaining=Array.from({length:count},(_,i)=>i).filter(i=>!done.has(i));
        // Limit Worker fan-out and wait for every in-flight response before
        // allowing a retry. The server never resets an already issued login.
        while(remaining.length){
          if(api.user?.id!==owner)throw new CourseError('expired');
          const responses=await Promise.allSettled(remaining.splice(0,3).map(async index=>{
            await api.students({op:'issue',batch:id,index});done.add(index);showProgress();
          }));
          const failure=responses.find(r=>r.status==='rejected');
          if(failure)throw failure.reason;
        }
      }catch(error){
        submit.querySelector('.ui-label').textContent=t('retry');
        info.textContent=done.size+' / '+count+' · '+t('batchRetry');
        throw error;
      }finally{content.removeAttribute('aria-busy');}
      const first='studente'+range.first,last='studente'+(range.first+count-1);
      const result=title(t('batchReady'),first+(count>1?' – '+last:''));
      result.dataset.batchCount=String(count);
      content.replaceChildren(result,hint(t('batchPassword')),hint(t('batchWarning')),button('confirm',close,'primary'));
      await refresh();
    }
    const submit=button('batchCreate',create,'primary','plus');
    content.append(amount.node,info,progress,hint(t('batchPassword')),hint(t('batchWarning')),submit);
    amount.input.select();
    amount.input.addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();submit.click();}});
  }
  function group(existing=null){
    const content=pane(existing?existing.name:t('createGroup'));
    const name=field('groupName','',32),checks=el('div','cd-checks');
    if(!existing)content.append(name.node);
    const members=new Set(existing?.members||[]);
    function draw(query=''){
      checks.replaceChildren();
      for(const user of model().people){
        if(![user.login,user.label].join(' ').toLocaleLowerCase().includes(query))continue;
        const check=el('input');check.type='checkbox';check.checked=members.has(user.id);check.value=user.id;
        check.dataset.student=user.login;
        check.addEventListener('change',()=>{if(check.checked)members.add(user.id);else members.delete(user.id);});
        checks.append(el('label','course-check',check,member(user)));
      }
    }
    content.append(hint(t('newGroupHint')));
    if(existing)content.append(hint(t('editGroupHint')));
    if(model().people.length>6)content.append(search('findPeople',draw));
    if(!model().people.length)content.append(hint(t('emptyRoster')),button('add',()=>{navigate('students');account();},'outline','plus'));
    draw();
    content.append(checks,button(existing?'save':'addGroup',async()=>{
      const label=existing?.name||name.value.trim().normalize('NFC');
      if(!label)throw new CourseError('invalid');
      await api.groups({op:existing?'update':'create',name:label,revision:existing?.revision,members:[...members]});
      close();await refresh();navigate('team',label);notify(t('savedGroup'));
    },'primary'));
    if(!existing)name.input.focus();
  }
  return {list,account,group,batch,profile};
}
