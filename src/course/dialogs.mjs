import {t as translate,interfaceLocalization as lang} from '../localization.mjs';
import {createDialog} from '../ui/ui-dialog.mjs';

export const t=key=>translate('course.'+key);
export const date=value=>lang.formatDate(value,{dateStyle:'short',timeStyle:'short'});
export const size=bytes=>{
  const [factor,unit]=bytes>=1073741824?[1073741824,'GB']:bytes>=1048576?[1048576,'MB']:bytes>=1024?[1024,'kB']:[1,'B'];
  return lang.formatNumber(bytes/factor,{maximumFractionDigits:1})+' '+unit;
};
export function el(tag,css,...children){
  const node=document.createElement(tag);
  if(css)node.className=css;
  node.append(...children.filter(c=>c!==null&&c!==undefined&&c!==false));
  return node;
}
export const stack=(...nodes)=>el('div','course-stack',...nodes);
export const row=(...nodes)=>el('div','course-row',...nodes);
export const hint=str=>el('span','course-hint',str);
export const title=(name,meta)=>el('div','course-caption',el('b','',name),meta&&hint(meta));
export function feedback(p){
  const block=title(t('note')+' · '+t('version')+' '+p.submitted,p.note);
  block.classList.add('course-feedback');
  return block;
}
export function field(key,value='',max=96,type='text'){
  const input=el(type==='textarea'?'textarea':'input','ui-field-input course-input');
  if(type!=='textarea')input.type=type;
  input.dataset.field=key;
  input.autocomplete=type==='password'?'new-password':'off';
  input.autocapitalize='none';input.spellcheck=false;input.maxLength=max;input.value=value;
  const box=el('span',type==='textarea'?'ui-field course-note':'ui-field',input);box.dataset.text='';
  const node=el('label','course-field',t(key),box);
  return {node,input,get value(){return input.value;}};
}

const known=new Set(['service','unconfigured','invalidLogin','expired','denied','invalid','size','quota','conflict','changed','missing',
  'openFailed','format','duplicate','password','slowDown','offline','pending','closeTab','failRead','groupExists','batchLimit','samePassword','passwordMismatch','rosterChanged']);
export const problem=key=>t(known.has(key)?key:'unexpected');
export function courseDialogs(ctx,onExpired,onError){
  let active,lock=false;
  // Home may become visible while a sign-in is still checking local recovery.
  // Never present a freshly rendered control as clickable during that gap.
  function busy(value){
    lock=value;
    for(const node of document.querySelectorAll('button[data-course]'))node.disabled=value||node.hasAttribute('data-inactive');
  }
  async function run(fn){
    if(lock)return;
    const owner=active;
    busy(true);owner?.setBusy(true);owner?.setError();
    try {await fn();}
    catch(error){
      if(error.code==='expired'){onExpired();return;}
      if(active)active.setError(problem(error.code));else onError(problem(error.code));
    }finally{
      busy(false);owner?.setBusy(false);
    }
  }
  function button(key,fn,variant='ghost',glyph=''){
    const b=el('button','ui-button');
    b.type='button';b.disabled=lock;b.dataset.course=key;b.dataset.variant=variant;
    if(glyph)b.insertAdjacentHTML('beforeend',ctx.icon(glyph));
    b.append(el('span','ui-label',t(key)));
    b.addEventListener('click',()=>run(fn));
    return b;
  }
  const close=()=>{active?.close();active=null;};
  function show({heading,description='',body,submit,go,large=false,back,destructive=false,clean}){
    close();
    const actions=[{label:t(submit?'cancel':'close'),cancel:true}];
    if(submit)actions.push({label:t(submit),variant:destructive?'danger':'primary',id:'course-'+submit});
    const dialog=createDialog({size:large?'md':'sm',title:heading,description,body,actions,className:'course-dialog',
      overlays:ctx.overlays,icon:ctx.icon,closeLabel:t('close'),beforeClose:()=>!lock,
      onSubmit:()=>{if(go)run(go);return false;}});
    dialog.form.autocomplete='off';
    if(back)dialog.form.querySelector('.ui-dialog-foot').prepend(button('back',back,'ghost','arrow-left'));
    active=dialog;
    dialog.showModal().then(()=>{clean?.();if(active===dialog)active=null;});
    return dialog;
  }
  function confirm(submit,heading,description,go,back,destructive=false){
    return show({heading,description,submit,go,back,destructive});
  }
  return {button,show,confirm,close,run};
}
