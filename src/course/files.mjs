// Files are another view of Home, not a second application. Local projects
// continue to use the native Home controller and its existing platform actions.
import {t as translate} from '../localization.mjs';
import {STARTUP_CANVASES} from '../startup-document.mjs';
import {CourseError} from './client.mjs';
import {date,el,hint,row,size,stack,t,title,field} from './dialogs.mjs';
import {courseRoster} from './roster.mjs';
import {courseDetails} from './details.mjs';

export function courseFiles(ui){
  const {ctx,api,model,school,dialogs,teacher,sync,open,openId,refresh,start,logout,checkRecovery,needsRecovery}=ui;
  const {button,run}=dialogs;
  let page,desk,nav,main,aside,alert,board,query='',view='',group='',filter='',order='recentOrder',layout='gallery';
  let limit=48,selected='',watch=false,local=false,observer,batch,returnFocus=null;
  const pictures=new Map();
  const data=()=>model()||{groups:[],projects:[],people:[]};
  const here=()=>data().groups.find(g=>g.name===group);
  const scope=p=>p.archived?'trash':p.shared?'library':p.team?'team':p.owner===api.user.id?'files':'allFiles';
  function iconButton(key,glyph,go){
    const b=button(key,go,'ghost',glyph);
    b.className='ui-icon-button';
    b.querySelector('.ui-label').remove();b.title=t(key);b.setAttribute('aria-label',b.title);
    return b;
  }
  function select(key,pairs,chosen){
    const field=el('select','cd-select');
    field.dataset.field=key;field.setAttribute('aria-label',t(key));
    for(const [value,text] of pairs)field.add(new Option(text,value,false,value===chosen));
    return field;
  }
  function search(key,change,value=''){
    const box=el('label','ui-field home-search');box.dataset.size='sm';
    box.insertAdjacentHTML('beforeend',ctx.icon('search'));
    const input=el('input','ui-field-input');
    input.type='search';input.autocomplete='off';input.placeholder=t(key);input.value=value;
    input.setAttribute('aria-label',t(key));input.dataset.field=key;
    input.addEventListener('input',()=>change(input.value.toLocaleLowerCase().trim()));
    box.append(input);return box;
  }
  const tools={...ui,button,iconButton,pane,navigate,search,select,close,notify,inspect};
  const roster=courseRoster(tools);

  // Only visible cards fetch images. Reuse up to 64 thumbnails across searches
  // (at most 3 MiB), never across a Home session. Tokens never enter <img> URLs.
  function forget(key){
    URL.revokeObjectURL(pictures.get(key));
    pictures.delete(key);
  }
  function release(){
    observer?.disconnect();batch?.abort();
    for(const key of pictures.keys())forget(key);
  }
  function observe(){
    observer?.disconnect();batch?.abort();
    batch=new AbortController();
    const {signal}=batch;
    const queue=[];
    let active=0;
    async function load(art,item){
      const key=item.id+':'+item.head;
      let url=pictures.get(key);
      if(!url){
        const blob=await api.preview(item,signal);
        if(signal.aborted||!art.isConnected)return;
        url=URL.createObjectURL(blob);
        if(pictures.size>=64)forget(pictures.keys().next().value);
      }
      pictures.delete(key);pictures.set(key,url);
      const image=el('img','home-project-image');image.alt='';image.src=url;
      art.replaceChildren(image);
    }
    function drain(){
      while(!signal.aborted&&active<6&&queue.length){
        const art=queue.shift(),item=data().projects.find(p=>p.id===art.dataset.preview);
        if(!item||!art.isConnected)continue;
        active++;
        // Missing thumbnails never block opening or saving the actual file.
        void load(art,item).catch(()=>{}).finally(()=>{active--;drain();});
      }
    }
    observer=new IntersectionObserver(entries=>{
      for(const entry of entries){
        if(!entry.isIntersecting||signal.aborted)continue;
        observer.unobserve(entry.target);queue.push(entry.target);
      }
      drain();
    },{root:page,rootMargin:'100px'});
  }
  function notify(message,negative=false){
    if(!alert||local||!ctx.home.shown)return false;
    alert.replaceChildren(el('span','',message),iconButton('close','close',()=>{alert.hidden=true;}));
    alert.hidden=false;alert.toggleAttribute('data-error',negative);
    alert.scrollIntoView({block:'nearest'});return true;
  }
  function clearPanel(){
    if(!aside)return;
    selected='';watch=false;aside.replaceChildren();aside.hidden=true;
    desk.removeAttribute('data-inspect');
    board?.querySelector('[data-current]')?.removeAttribute('data-current');
  }
  function close(){
    clearPanel();if(alert)alert.hidden=true;
    if(returnFocus?.isConnected)returnFocus.focus();
  }
  function pane(heading,id=''){
    if(aside.hidden)returnFocus=document.activeElement;
    clearPanel();alert.hidden=true;
    selected=id;aside.hidden=false;
    const content=stack();
    const label=el('h2','home-section-title',heading);label.tabIndex=-1;
    aside.append(row(label,iconButton('close','close',close)),content);
    desk.setAttribute('data-inspect','');
    for(const card of board?.querySelectorAll('[data-file]')||[])card.toggleAttribute('data-current',card.dataset.file===id);
    aside.scrollTop=0;label.focus({preventScroll:true});aside.scrollIntoView({block:'nearest'});
    return content;
  }
  function inspect(p){courseDetails(tools,p);}
  function navigate(next,team='',owner=''){
    view=next;group=team;filter=owner;query='';limit=48;local=false;clearPanel();
    if(alert)alert.hidden=true;
    if(page)page.scrollTop=0;
    draw();
  }
  function focus(p){
    navigate(scope(p),p.team);
    if(!model())return;
    if(desk){
      inspect(data().projects.find(f=>f.id===p.id)||p);
      watch=true;
    }
  }
  function update(){
    if(!api.user||!desk||!ctx.home.shown||local)return;
    const visible=new Set(data().projects.filter(p=>p.preview&&!p.archived).map(p=>p.id+':'+p.head));
    for(const key of pictures.keys())if(!visible.has(key))forget(key);
    if(group&&model()&&!here())navigate(teacher()?'allFiles':'files');
    draw();
    if(watch&&selected&&!aside.querySelector('details[open]')){
      const p=data().projects.find(f=>f.id===selected);
      if(p&&!aside.querySelector('textarea')?.value)inspect(p);
      else if(!p)close();
    }
  }
  function leave(){
    clearPanel();release();local=false;
    if(desk){desk.remove();desk=nav=main=aside=alert=board=returnFocus=null;}
    page?.removeAttribute('data-files');
  }
  function reset(){
    leave();view='';filter=group=query='';order='recentOrder';layout='gallery';limit=48;
  }
  function mount(root){
    if(desk)return;
    page=root.querySelector('.home-page');
    desk=el('div','cd-desk');
    nav=el('nav','cd-nav');nav.setAttribute('aria-label',t('semester'));
    main=el('section','cd-main');aside=el('aside','cd-pane');aside.hidden=true;
    alert=el('div','cd-alert');alert.hidden=true;alert.setAttribute('role','status');
    desk.append(nav,el('div','cd-content',alert,main),aside);
    // A Home refresh can arrive after the student starts using the inspector.
    // Never collapse a disclosure, erase typed text or reset keyboard focus.
    for(const event of ['pointerdown','keydown','input'])aside.addEventListener(event,()=>{watch=false;});
    desk.addEventListener('keydown',e=>{if(e.key==='Escape'&&!aside.hidden){e.stopPropagation();if(!aside.querySelector('[aria-busy]'))close();}});
    page.prepend(desk);
    if(!view)view=teacher()?'allFiles':'files';
    draw();
  }
  function show(){local=false;draw();}
  function localHome(){
    close();release();local=true;page.removeAttribute('data-files');desk.hidden=true;page.scrollTop=0;
  }
  function drawNav(){
    const user=api.user;
    const identity=row(el('span','cd-avatar',user.label.charAt(0).toLocaleUpperCase()),
      title(user.label,teacher()?t('teacher'):'@'+user.login));
    identity.classList.add('cd-me');
    if(!teacher())identity.append(iconButton('profile','settings',roster.profile));
    nav.replaceChildren(identity);
    const link=(key,glyph,team='')=>{
      const b=button(key,()=>navigate(key,team),'ghost',glyph);
      b.classList.add('cd-link');
      if(key==='students'&&data().pendingDeletes?.length){
        b.querySelector('.ui-label').append(' · '+t('finishCleanup'));
      }
      if(team){b.querySelector('.ui-label').textContent=team;b.dataset.group=team;}
      if(view===key&&team===group)b.setAttribute('aria-current','page');
      nav.append(b);
    };
    if(teacher())link('allFiles','layers');
    link('files','folder');
    if(teacher())link('students','person');
    link('library','book');
    if(teacher()||data().groups.length){
      const cap=row(el('span','cd-label',t('groups')));
      if(teacher())cap.append(iconButton('createGroup','plus',()=>roster.group()));
      nav.append(cap);
      for(const g of data().groups)link('team','folder',g.name);
      if(teacher()&&!data().groups.length)nav.append(button('createGroup',()=>roster.group(),'ghost','folder-plus'));
    }
    const localLink=button('local',localHome,'ghost','home');localLink.classList.add('cd-link','cd-local');
    nav.append(localLink);if(teacher())link('trash','trash');
    if(data().space){
      const {used,quota}=data().space,capacity=el('progress','cd-meter');
      capacity.max=quota;capacity.value=used;capacity.setAttribute('aria-label',t('classSpace'));
      const space=el('div','cd-space',capacity,hint(size(used)+' / '+size(quota)));
      space.title=t('storageHint');nav.append(space);
    }
    nav.append(button('logout',logout,'outline'));
  }
  function create(){
    const panel=pane(t('newFile')),name=field('projectName',t('newName'));
    const destination=select('savedIn',[['',t('files')],...data().groups.map(g=>[g.name,g.name])],group);
    const access=hint('');
    const change=()=>{access.textContent=t(destination.value?'groupPersonal':teacher()?'staffAccess':'myAccess');};
    destination.addEventListener('change',change);change();
    const shapes=el('div','cd-shapes');let shape='landscape';
    for(const [key,canvas] of Object.entries(STARTUP_CANVASES)){
      const choice=button('newFile',()=>{
        shape=key;
        for(const node of shapes.children)node.setAttribute('aria-pressed',String(node===choice));
      });
      choice.dataset.shape=key;choice.className='home-start-tile';
      choice.setAttribute('aria-pressed',String(shape===key));
      const sheet=el('i','home-start-sheet');
      sheet.style.setProperty('--ratio',String(canvas.width/canvas.height));
      choice.replaceChildren(el('span','home-start-art',sheet),el('span','home-start-text',
        el('b','',translate('home.start.'+key)),el('small','',canvas.width+' × '+canvas.height)));
      shapes.append(choice);
    }
    const make=button('make',()=>{
      if(!name.value.trim())throw new CourseError('invalid');
      return start(name.value.trim(),destination.value,shape);
    },'primary','plus');
    name.input.addEventListener('keydown',e=>{if(e.key==='Enter'){e.preventDefault();make.click();}});
    panel.append(name.node,shapes,el('label','course-field',t('savedIn'),destination),access,make);
    name.input.select();
  }
  function upload(){
    const input=el('input');input.type='file';input.accept='.styk';
    const owner=api.user.id,team=group;
    input.addEventListener('change',()=>run(async()=>{
      const file=input.files[0];
      if(!file||api.user?.id!==owner)return;
      if(file.size>33554432)throw new CourseError('size');
      if(file.size<8||await file.slice(0,4).text()!=='STYK')throw new CourseError('format');
      const name=file.name.replace(/\.styk$/i,'').slice(0,96)||t('newName');
      await openId(await api.write(null,file,name,team));
    }));
    input.click();
  }
  function controls(){
    const people=view==='students';
    const find=search(people?'findPeople':'search',q=>{query=q;limit=48;paint();},query);
    const bar=el('div','cd-bar',find);
    if(people)return bar;
    if(view==='allFiles'&&data().people.length){
      const person=select('filter',[['',t('everyone')],['submitted',t('showSubmissions')],
        ...data().people.map(u=>[u.id,u.label+' · @'+u.login]),...data().groups.map(g=>['g:'+g.name,t('team')+' · '+g.name])],filter);
      person.addEventListener('change',()=>{filter=person.value;limit=48;paint();});
      bar.append(person);
    }
    const orderBy=select('sortBy',[['recentOrder',t('recentOrder')],['azOrder',t('azOrder')]],order);
    orderBy.addEventListener('change',()=>{order=orderBy.value;paint();});
    const layoutControl=el('div','ui-segmented home-layout');layoutControl.dataset.size='sm';
    for(const key of ['gallery','rows']){
      const b=iconButton(key,key==='gallery'?'tiles':'list',()=>{
        layout=key;board.dataset.layout=key==='gallery'?'grid':'list';
        for(const node of layoutControl.children)node.setAttribute('aria-pressed',String(node===b));
      });
      b.className='ui-segmented-item';b.setAttribute('aria-pressed',String(layout===key));
      layoutControl.append(b);
    }
    bar.append(orderBy,layoutControl,iconButton('refresh','clock',refresh));
    return bar;
  }
  function card(p){
    const card=el('article','home-project');card.dataset.file=p.id;
    card.toggleAttribute('data-current',selected===p.id);
    if(sync.isOpen(p.id))card.dataset.state='open';
    const art=el('span','home-project-art');
    art.setAttribute('aria-hidden','true');
    const glyph=el('span','home-project-glyph');glyph.insertAdjacentHTML('beforeend',ctx.icon('layers'));art.append(glyph);
    if(p.preview&&!p.archived){art.dataset.preview=p.id;observer.observe(art);}
    const identity=p.team||p.author,who=group?p.editor:identity;
    const when=date(p.updated),meta=(view==='files'?'':who+' · ')+when;
    const info=el('span','home-project-text',el('b','home-project-name',p.name),el('span','home-project-meta',meta));
    const details=()=>inspect(p);
    const opens=!(p.archived||(teacher()&&(!own(p)||p.shared)));
    const main=button(opens?'openThis':'details',opens?()=>open(p):details);
    main.className='home-project-open';main.replaceChildren();main.title=p.name;
    main.setAttribute('aria-label',(opens?t('openThis'):t('details'))+': '+p.name);
    const hasNote=(p.lastNote||p.note)&&!p.shared;
    const more=iconButton(hasNote?'fileNotes':'more',hasNote?'message':'more',details);
    more.classList.add('cd-card-action');more.dataset.size='sm';more.title=t(hasNote?'fileNotes':'fileInfo')+' · '+p.name;
    more.setAttribute('aria-label',more.title);
    if(hasNote)more.classList.add('cd-comment');
    card.append(art,info,el('span','home-project-col cd-owner',who),el('span','home-project-col cd-time',when),main,more);
    if(p.submitted||p.shared){
      const status=el('span','cd-flag',t(p.shared?'library':'submitted'));
      card.append(status);
    }
    return card;
  }
  const own=p=>p.owner===api.user.id;
  function accepts(p){
    if(view==='allFiles'){
      if(p.archived||p.shared)return false;
      if(filter==='submitted'&&!p.submitted)return false;
      if(filter&&filter!=='submitted'&&p.owner!==filter&&'g:'+p.team!==filter)return false;
    }else if(view==='team'){
      if(p.archived||p.team!==group)return false;
    }else if(view==='files'){
      if(!own(p)||p.team||p.archived||p.shared)return false;
    }else if(scope(p)!==view)return false;
    return !query||[p.name,p.author,p.editor,p.team].join(' ').toLocaleLowerCase().includes(query);
  }
  function empty(){
    const none=query||filter;
    const [label,body]=none?['noResults']:{
      files:['emptyMine','emptyMineHint'],allFiles:['emptyClass','emptyClassHint'],
      team:['emptyTeam','groupAccess'],library:['emptyExercises',teacher()?'publishHow':'exerciseHint'],trash:['emptyTrash']
    }[view]||['nothing'];
    const art=el('div','cd-illustration');
    if(!none&&view!=='trash'){
      // Three poses from the same little walk cycle. Static art is for empty
      // folders only; populated cards always show the student's own stage.
      art.insertAdjacentHTML('beforeend',`<svg viewBox="0 0 270 105" fill="none" stroke="currentColor"
        stroke-width="6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path opacity=".2" stroke-width="2" d="M12 93H258"/><g opacity=".18">
        <circle cx="64" cy="21" r="10" fill="currentColor" stroke="none"/>
        <path d="M61 35L56 58L36 66L19 54M56 58L75 71L80 90M44 54L50 40L60 37L74 49L84 41"/></g>
        <g opacity=".42"><circle cx="135" cy="25" r="10" fill="currentColor" stroke="none"/>
        <path d="M130 39L124 61L116 75L102 90M124 61L141 61L134 79M117 35L110 48L130 41L139 53L151 51"/></g>
        <circle cx="211" cy="17" r="10" fill="currentColor" stroke="none"/>
        <path d="M206 31L194 54L175 76L153 74M194 54L218 55L234 73M175 49L185 34L205 34L218 46L236 30"/>
        <path d="M246 17L252 10M252 26L262 25" stroke-width="3"/></svg>`);
    }
    const state=el('section','cd-empty',art,el('h3','home-section-title',t(label)),body&&hint(t(body)));
    if(view==='allFiles'&&!none&&!data().people.length)state.append(button('add',()=>{navigate('students');roster.account();},'outline','person'));
    return state;
  }
  function paint(){
    if(!board)return;
    board.replaceChildren();observe();
    if(view==='students'){roster.list(board,query);return;}
    const files=data().projects.filter(accepts);
    if(order==='azOrder')files.sort((a,b)=>a.name.localeCompare(b.name,undefined,{numeric:true}));
    if(!files.length){board.append(empty());return;}
    for(const p of files.slice(0,limit))board.append(card(p));
    if(files.length>limit)board.append(button('nextPage',()=>{limit+=48;paint();},'outline'));
  }
  function draw(){
    if(!desk||!api.user||local)return;
    desk.hidden=false;page.setAttribute('data-files','');drawNav();
    const back=button('returnEditor',()=>ctx.home.hide(),'ghost','arrow-right');
    back.dataset.size='sm';
    const line=el('div','cd-path',el('span','',school()),back);
    main.replaceChildren(line);
    if(!model()||needsRecovery()){
      main.append(needsRecovery()?button('recovery',checkRecovery,'primary'):
        row(hint(t('draftLoading')),button('refresh',async()=>{await refresh();await checkRecovery();},'outline')));
      return;
    }
    const header=el('header','cd-head',el('h1','home-title',group||t(view)));
    if(teacher()&&here())header.append(button('manageMembers',()=>roster.group(here()),'outline','person'));
    if(view==='students')header.append(button('batch',roster.batch,'outline','layers'),button('add',()=>roster.account(),'primary','plus'));
    if(['files','allFiles','team'].includes(view)){
      header.append(iconButton('importStyk','upload',upload),button('newFile',create,'primary','plus'));
    }
    main.append(header);
    const sub=view==='team'?t('groupPersonal'):view==='files'?t(teacher()?'staffAccess':'myAccess'):
      view==='library'?t(teacher()?'publishHow':'exerciseHint'):view==='trash'?t('recoverTrash'):'';
    if(sub)main.append(hint(sub));
    board=el('div',view==='students'?'cd-roster':'home-list cd-board');
    board.dataset.layout=layout==='gallery'?'grid':'list';
    main.append(controls(),board);paint();
  }
  return {mount,reset,focus,update,clearPanel,show,leave,error:message=>notify(message,true)};
}
