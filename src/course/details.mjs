// File inspector. All mutations carry the version the person actually selected.
// The destructive operations have an inline confirmation, not a second dialog.
import {date,el,feedback,field,hint,problem,row,size,stack,t,title} from './dialogs.mjs';
import {CourseError} from './client.mjs';

export function courseDetails(ui,p){
  const {api,sync,model,teacher,button,pane,refresh,navigate,select,open,openId,notify,inspect,close}=ui;
  const own=p.owner===api.user.id,staff=teacher(),manage=own||staff,other=staff&&!own;
  const panel=pane(t('fileInfo'),p.id),version=v=>t('version')+' '+v;
  const file=title(p.name,[p.team||p.author,version(p.head),size(p.bytes)].join(' · '));
  file.classList.add('cd-name');
  const facts=row(file);
  if(manage&&!p.archived)facts.append(ui.iconButton('rename','settings',()=>{
    const change=field('projectName',p.name);
    const apply=button('save',async()=>{
      if(!change.value.trim())throw new CourseError('invalid');
      await action('rename',{name:change.value.trim()});notify(t('renameSaved'));
    },'primary');
    facts.replaceChildren(change.node,row(button('cancel',()=>inspect(p)),apply));
    change.input.select();
    change.input.addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();apply.click();}});
  }));
  panel.append(facts);

  async function action(op,args={},clear=false){
    if(['restore','archive','publish'].includes(op)){
      if(!await sync.closeSaved(p.id))throw new CourseError('pending');
      if(!ui.ctx.home.shown)ui.ctx.home.show({focus:false});
    }
    await api.action(p,op,args);await refresh();
    const next=model().projects.find(x=>x.id===p.id);
    if(clear||!next)close();else inspect(next);
  }
  function ask(key,message,yes,negative=false){
    const control=button(key,()=>{
      control.replaceWith(stack(hint(message),row(button('cancel',()=>inspect(p)),
        button('confirm',yes,negative?'danger':'primary'))));
    });
    return control;
  }
  if(p.archived){
    if(!staff){close();return;}
    panel.append(hint(t('recoverTrash')),button('restore',()=>action('archive',{value:false},true),'primary'));
    return;
  }
  if(p.shared){
    panel.append(hint(t('exerciseHint')),button(staff?'reviewCopy':'start',()=>open(p),'primary','play'));
    if(staff&&own)panel.append(ask('withdraw',t('withdrawHint'),()=>action('publish',{value:false},true)));
    return;
  }

  panel.append(hint(t(other?'teacherAccess':p.team?'groupAccess':staff?'staffAccess':'myAccess')));
  if(sync.current()?.id===p.id&&sync.current().incoming)panel.append(hint(t('incoming')));
  if(other){
    const copy=button('reviewCopy',()=>openIdCopy(p.head),'outline','eye');
    panel.append(copy);
  }else panel.append(button('openThis',()=>open(p),'outline','play'));
  function openIdCopy(v){
    return api.action(p,'copy',{v,name:p.name.slice(0,68)+' · '+p.author.slice(0,22)}).then(openId);
  }
  if(!staff&&(p.source||p.submitted)){
    if(p.submitted===p.head)panel.append(hint(t('addressed')+' · '+version(p.head)));
    else panel.append(button(p.submitted?'update':'submit',async()=>{
      if(!await sync.flush())throw new CourseError('pending');
      await action('submit');notify(t('exerciseSent'));
    },'outline','clipboard'));
  }
  if(own&&!p.team&&model().groups.length){
    const sharing=el('details','cd-fold',el('summary','',t('copyGroup')));
    const group=select('chosenGroup',model().groups.map(g=>[g.name,g.name]));
    sharing.append(stack(hint(t('sharedHint')),group,button('createCopy',async()=>{
      if(!await sync.flush())throw new CourseError('pending');
      const target=group.value,copy=await api.action(p,'copy',{toTeam:target});
      await refresh();navigate('team',target);
      const item=model().projects.find(x=>x.id===copy.id);
      if(item)inspect(item);
    },'primary')));
    panel.append(sharing);
  }
  if(staff&&own&&!p.team){
    const check=el('input');check.type='checkbox';
    const share=el('details','cd-fold',el('summary','',t('chooseTemplate')));
    share.append(stack(hint(t('publishHint')),el('label','course-check',check,t('permission')),
      button('publish',async()=>{
        if(!check.checked)throw new CourseError('invalid');
        await action('publish',{value:true},true);navigate('library');notify(t('templateSaved'));
      },'primary','book')));
    panel.append(share);
  }

  const notes=stack(),thread=stack();
  notes.classList.add('cd-notes');
  notes.append(el('h3','home-section-title',t('fileNotes')));
  if(p.note)notes.append(feedback(p));
  if(other||staff&&p.team){
    const note=field('note','',400,'textarea');
    note.input.placeholder=t('replyHint');
    const chosen=p.submitted?select('version',[[String(p.head),version(p.head)],
      ['submission',t('submitted')+' · '+version(p.submitted)]]):null;
    const post=button('sendNote',async()=>{
      if(!note.value.trim())throw new CourseError('invalid');
      const body=note.value.trim();
      if(chosen?.value==='submission')await action('review',{note:body,submitted:p.submitted});
      else await action('comment',{note:body,v:p.head});
    },'primary','message');
    note.node.replaceChildren(note.node.lastElementChild);
    note.input.setAttribute('aria-label',t('note'));
    notes.append(note.node,hint(t('shareNotes')),row(chosen,post));
    if(p.submitted)notes.append(button('submitted',()=>openIdCopy(p.submitted),'ghost','eye'));
  }
  notes.append(thread);panel.append(notes);
  if(p.lastNote){
    void api.notes(p).then(items=>{
      if(!thread.isConnected)return;
      for(const item of items){
        const comment=title([item.author,version(item.v),date(item.created)].join(' · '),item.body);
        comment.classList.add('course-feedback');thread.append(comment);
      }
    }).catch(e=>{if(thread.isConnected)thread.append(hint(problem(e.code)));});
  }else if(!p.note&&!staff)thread.append(hint(t('noNotes')));
  const history=el('details','cd-fold',el('summary','',t('history')));
  history.addEventListener('toggle',async()=>{
    if(!history.open||history.childElementCount>1)return;
    const timeline=stack();
    history.append(timeline);
    try{
      const items=await api.history(p);
      if(!timeline.isConnected)return;
      for(const item of items){
        const restore=manage&&item.v!==p.head?
          ask('restore',t('restoreHint'),async()=>{await action('restore',{v:item.v});notify(t('restored'));}):null;
        timeline.append(row(title(version(item.v),date(item.created)),restore));
      }
    }catch(error){timeline.append(hint(problem(error.code)));}
  });
  panel.append(history,hint(t('editor')+': '+p.editor+' · '+date(p.updated)));
  if(staff)panel.append(ask('archive',t('archHint'),()=>action('archive',{value:true},true),true));
}
