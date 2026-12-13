// Real renderer + Electron on a disposable profile. No remote course, cloud
// credentials, analytics, real names or production projects are used.
import assert from 'node:assert/strict';
import {mkdtemp,writeFile,mkdir,readFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {launchChromium,_electron} from '../tests/support/playwright.mjs';
import {preview} from './course-demo.mjs';
import {random} from '../course/secrets.mjs';

const root=path.resolve(fileURLToPath(new URL('../',import.meta.url)));
const dir=await mkdtemp(path.join(tmpdir(),'styk-course-'));
const profile=path.join(dir,'profile'),teacher=random(20);
let app,browser,assets,p,offline=false,password,matePassword,stage='startup';
const errors=[];
const step=name=>{stage=name;console.log('TEST',name);
  if(process.env.STYK_COURSE_SHOTS)void writeFile(path.join(process.env.STYK_COURSE_SHOTS,'stage.txt'),stage);
};
const loc=s=>p.locator(s);
const button=key=>loc(`[data-course="${key}"]:visible`).first();
const click=key=>button(key).click();
const home=()=>loc('.band-home').first().click();
const pane=key=>loc('.cd-pane [data-course="'+key+'"]').click();
const file=name=>loc('.cd-board [data-file]').filter({has:p.getByText(name,{exact:true})}).first();
const openFile=name=>file(name).locator('.home-project-open').click();
const info=name=>file(name).locator('.cd-card-action').click();
const fold=index=>loc('.cd-pane .cd-fold > summary').nth(index).click();
const noDialogs=async()=>assert.equal(await loc('dialog[open]').count(),0);
const widthFits=async()=>assert(await loc('.home-page').evaluate(n=>n.scrollWidth<=n.clientWidth+1&&[...n.querySelectorAll('.cd-pane,.cd-main')].every(e=>e.scrollWidth<=e.clientWidth+1&&e.getBoundingClientRect().right<=innerWidth+1)));

const confirm=key=>loc('#course-'+key).click();
const input=(key,value)=>loc(`[data-field="${key}"]`).fill(value);
const saved=async()=>{await button('saved').waitFor({timeout:20000});assert.equal(await p.evaluate(()=>styk.editor.dirty),false);};
const art=()=>p.evaluate(()=>JSON.stringify(styk.editor.evaluatedFrame.objects.map(o=>[o.unique_id,o.root_x,o.root_y,o.rotation,o.scale])));
// Tab activation commits before the controls repaint. Check the visible value
// after the new editor becomes current, not the previous tab's last frame.
const fps=async expected=>{
  await p.waitForFunction(value=>Number(document.getElementById('fps').value)===value,expected,{timeout:10000});
  return p.evaluate(()=>Number(document.getElementById('fps').value));
};
const edit=value=>p.evaluate(v=>{
  const e=styk.editor;
  e.setFPS(v);
  // Distinguishable real stage artwork, not fixture thumbnails. Verify later
  // that group edits to the figure do not bleed into the private original.
  if(![15,16,18,25].includes(v))return;
  e.select(e.evaluatedFrame.objects[0].unique_id,-1);
  if(v===15){e.setFigureColor('#5b49db');e.scaleSelection(1.7);e.rotateSelection(0.27);}
  if(v===16){
    e.moveSelection(-145,0);e.rotateSelection(0.12);
    e.duplicateSelection();e.moveSelection(245,0);e.rotateSelection(-0.25);e.setFigureColor('#ed6339');
  }
  if(v===18){e.rotateSelection(-0.38);e.scaleSelection(1.24);}
  if(v===25){e.setFigureColor('#ed6339');e.rotateSelection(-0.63);}
},value);
const capture=async name=>{
  if(!process.env.STYK_COURSE_SHOTS)return;
  // Wait for real, authenticated thumbnail loads (not a decorative placeholder).
  if(name.startsWith('files-')&&!name.includes('mobile')){
    await p.waitForFunction(()=>[...document.querySelectorAll('.cd-board [data-preview]')]
      .filter(el=>el.getBoundingClientRect().top<innerHeight).every(el=>el.querySelector('img')?.naturalWidth>0),null,{timeout:5000});
  }
  const output=path.join(process.env.STYK_COURSE_SHOTS,name+'.png');
  if(app){
    // Use Electron's own capture for the desktop DPI, not a crop measured
    // in logical pixels by Playwright's browser screenshot path.
    const png=await app.evaluate(async({BrowserWindow})=>{
      const win=BrowserWindow.getAllWindows().find(w=>!w.isDestroyed());
      return (await win.webContents.capturePage()).toPNG().toString('base64');
    });
    await writeFile(output,Buffer.from(png,'base64'));
  }else await p.screenshot({animations:'disabled',path:output,timeout:6000});
};
async function ready(page){
  p=page;p.setDefaultTimeout(app?20000:8000);
  p.on('pageerror',e=>errors.push(e.message));
  await p.waitForFunction(()=>window.styk?.ready,null,{timeout:45000});
  const welcome=p.getByRole('button',{name:'Close welcome screen'});
  if(await welcome.isVisible())await welcome.click();
  if(!await button('enter').isVisible())await loc('.band-home').first().click();
  await button('enter').waitFor();
}
const chosen=new Map(),temporary=new Map();
async function login(student=false){
  const numbered=Number.isInteger(student)?'studente'+student:null;
  const username=numbered||(student==='mate'?'demo.mate':student?'demo.pupil':'docente');
  await click('enter');await input('username',username);
  const initial=numbered?numbered+'password':student==='mate'?matePassword:student?password:teacher;
  await input('secret',chosen.get(username)||temporary.get(username)||initial);await confirm('login');
  if(student&&!chosen.has(username)){
    await loc('#course-setPassword').waitFor();
    assert.equal(await loc('[data-field=secret]').count(),0);
    assert.equal(await loc('[data-course=newFile]:visible').count(),0);
    if(student===11&&!app)await capture('choose-password');
    const secret=random(20);
    await input('newPassword',secret);await input('again',secret);await confirm('setPassword');
    temporary.delete(username);chosen.set(username,secret);
  }
  if(!app)await button('newFile').waitFor();
  else await loc('[data-course=newFile]:visible, #course-recovery:visible').first().waitFor();
}
async function addBatch(count,first){
  await click('batch');await input('batchAmount',String(count));
  if(first===11)await capture('students-batch');
  await pane('batchCreate');
  const done=loc('[data-batch-count="'+count+'"]');
  await done.waitFor({timeout:35000});
  assert.equal(await done.locator('.course-hint').textContent(),'studente'+first+' – studente'+(first+count-1));
  await pane('confirm');await noDialogs();
  const issued=loc('.cd-student[data-account^=studente]');
  assert.equal(await issued.count(),first+count-1);
  if(first===1)assert.deepEqual(await issued.evaluateAll(rows=>rows.map(el=>el.dataset.account)),
    Array.from({length:count},(_,i)=>'studente'+(i+1)));
}
async function renameStudent(label){
  assert.equal(await loc('[data-course=trash]').count(),0);
  await click('profile');await input('displayName',label);
  if(!app)await capture('student-profile');
  await pane('save');await loc('.cd-me').filter({hasText:label}).waitFor();
  assert((await loc('.cd-me').innerText()).includes('@studente11'));
}
async function logout(){
  await click('logout');await confirm('logout');await button('enter').waitFor();
  assert.equal(await loc('[data-course-tab]').count(),0);
  assert.equal(await loc('[data-field="secret"]').count(),0);
}
try{
  assets=await preview(teacher);
  browser=await launchChromium({channel:process.platform==='win32'?'msedge':'chrome',headless:true});
  async function web(){
    const page=await browser.newPage({viewport:{width:1440,height:940},locale:'it-IT',serviceWorkers:'block'});
    await page.addInitScript(()=>{globalThis.stykStartupView='home';});
    await page.route('**/*',async r=>{
      const u=new URL(r.request().url());
      if(u.origin!==assets.origin)return r.abort();
      if(!u.pathname.startsWith('/courses/v1/'))return r.continue();
      if(offline&&r.request().method()==='PUT')return r.abort();
      return r.continue();
    });
    p=page;
    await p.goto(assets.origin);
    await ready(page);
    await loc('.brand[data-action=menu]').click();await loc('#menu [data-action=settings]').click();
    await loc('.styk-settings [data-setting=locale]').selectOption('it');
    await p.waitForFunction(()=>styk.localization.localization.locale==='it');
    await p.getByRole('button',{name:'Chiudi impostazioni',exact:true}).click();
  }
  await web();
  step('Logged-out Home and renderer picture path do not require a course');
  await click('enter');await p.keyboard.press('Escape');
  await loc('.home-start-tile').first().click();
  await loc('.home').waitFor({state:'hidden'});await home();await button('enter').waitFor();
  assert.equal(await loc('[data-course-tab]').count(),0);assert.deepEqual(errors,[]);
  step('Teacher issues a one-time generated credential');
  await login();await click('students');await click('add');
  await input('name','Ada');await input('username','demo.pupil');
  await capture('course-account');await pane('make');
  password=await loc('.course-once').innerText();assert.ok(password.length>=16);
  await pane('confirm');await click('add');await input('name','Leo');await input('username','demo.mate');await pane('make');
  matePassword=await loc('.course-once').innerText();await pane('confirm');
  assert.equal(await loc('.course-once').count(),0);await noDialogs();
  step('Number-only batch creation: first ten, then five more');
  await addBatch(10,1);await addBatch(5,11);await logout();
  step('Student renames only their own display label; same login remains visible');
  await login(11);await renameStudent('Marta R.');await logout();
  await login();await click('students');
  await loc('.cd-student[data-account=studente11]').filter({hasText:'Marta R.'}).waitFor();
  step('Teacher temporarily resets a student from their row, without a modal');
  await loc('.cd-students > .course-row').filter({has:loc('[data-account=studente11]')}).locator('[data-course=reset]').click();
  const next=random(20);
  await input('temporary',next);await pane('reset');
  assert((await loc('.course-once').innerText())===next);
  await pane('confirm');await noDialogs();
  chosen.delete('studente11');temporary.set('studente11',next);
  await p.setViewportSize({width:390,height:844});await widthFits();
  await loc('[data-account=studente11]').click();await pane('deleteStudent');
  await loc('.cd-impact').waitFor();await widthFits();
  assert.equal(await loc('.cd-impact dt').first().textContent(),'File personali');
  await capture('students-mobile');
  await p.setViewportSize({width:1440,height:940});await widthFits();
  await capture('students-retire');await pane('cancel');await pane('close');
  step('Teacher forms a two-student group inline');
  await click('createGroup');await input('groupName','Studio Blu');
  await loc('[data-student="demo.pupil"]').check();await loc('[data-student="demo.mate"]').check();
  await capture('files-members');await pane('addGroup');await button('manageMembers').waitFor();
  await click('manageMembers');assert.equal(await loc('.cd-pane input:checked').count(),2);await pane('close');
  await noDialogs();await click('local');await loc('.home-start-tile').first().waitFor();await click('returnFiles');
  step('Local document copied into an independent course tab');
  await click('returnEditor');await click('copyPersonal');
  await saved();assert.equal(await loc('[data-course-tab]').count(),1);
  step('Teacher renames and explicitly shares a template');
  const lesson='Salto in 12 pose';
  await click('saved');await pane('rename');await input('projectName',lesson);await pane('save');
  await loc('.cd-pane .cd-name').filter({hasText:lesson}).waitFor();await noDialogs();
  await fold(1);await loc('.cd-pane .course-check input').check();await pane('publish');
  await file(lesson).waitFor();await logout();
  step('Web student starts a personal copy, edits and submits');
  await login(true);await click('library');await capture('course-home');
  await openFile(lesson);await saved();await edit(18);await saved();assert.equal(await fps(18),18);
  await click('submit');await button('submitted').waitFor();await capture('course-editor');await home();
  step('Native new animation, autosave, share copy to a group');
  const testName='Corsa · fotogrammi chiave',teamName='Storyboard · apertura';
  async function create(name,shape='landscape'){
    await click('newFile');await input('projectName',name);
    await loc('[data-shape="'+shape+'"]').click();await pane('make');await saved();
  }
  await click('files');await create(testName,'portrait');await edit(15);await saved();const originalPose=await art();await click('saved');
  await fold(0);await pane('createCopy');await button('manageMembers').waitFor({state:'hidden'});
  await loc('.cd-nav [data-group][aria-current]').waitFor();await file(testName).waitFor();
  await pane('close');await create(teamName);await edit(16);await saved();await logout();
  step('A second real student edits the same file and cannot see personal files');
  await login('mate');assert.equal(await file(lesson).count(),0);await click('team');
  await openFile(testName);await saved();assert.equal(await fps(15),15);await edit(25);await saved();await logout();
  step('Teacher sees all files, posts a note before submission, and reviews a submitted version');
  await login();await info(lesson);
  const feedback='Bella posa. Rallenta il movimento del busto per mantenere il peso sul piede.\nPoi allunga il finale.';
  await loc('.cd-pane [data-field=version]').selectOption('submission');await input('note',feedback);await pane('sendNote');
  await loc('.cd-pane .course-feedback').waitFor();await pane('close');
  await loc('[data-field=filter]').selectOption({label:'Gruppo · Studio Blu'});await info(testName);
  const tip='Il passo è leggibile.\nProva a tenere il contatto per altri due fotogrammi.';
  await input('note',tip);await pane('sendNote');
  await loc('.cd-pane .course-feedback').waitFor();await noDialogs();
  await loc('[data-field=filter]').selectOption('');await capture('files-teacher');await widthFits();
  await p.setViewportSize({width:1024,height:768});await widthFits();await capture('files-projector');
  await p.setViewportSize({width:1440,height:940});await logout();
  step('Student sees the group note, shared edit, unaffected original and mobile feedback');
  await login(true);await click('team');await info(testName);
  assert.equal(await loc('.cd-pane .course-feedback .course-hint').textContent(),tip);
  await loc('.cd-board .home-project-image').nth(1).waitFor();
  assert.equal(await loc('.cd-pane [data-course=archive]').count(),0);
  await capture('files-group');await openFile(testName);await saved();assert.equal(await fps(25),25);
  await home();await click('files');await capture('files-student');
  await openFile(testName);await saved();assert.equal(await fps(15),15);assert.equal(await art(),originalPose);await home();
  await click('rows');await info(lesson);await p.setViewportSize({width:390,height:844});await widthFits();
  const note=loc('.cd-pane .course-feedback .course-hint');
  await note.waitFor();assert.equal(await note.textContent(),feedback);
  assert(await note.evaluate(n=>n.scrollWidth<=n.clientWidth+1&&n.scrollHeight<=n.clientHeight+1));
  await capture('files-mobile');await noDialogs();await pane('close');
  await p.setViewportSize({width:1440,height:940});await click('library');await openFile(lesson);
  await saved();assert.equal(await fps(18),18);
  await click('submitted');assert.equal(await loc('.cd-pane .course-feedback .course-hint').textContent(),feedback);
  await logout();await p.close();
  step('Desktop resumes that exact version and autosaves to the same service');
  await mkdir(profile,{recursive:true});
  await writeFile(path.join(profile,'stats-state.json'),JSON.stringify({v:1,enabled:false,noticeSeen:true}));
  async function desktop(){
  app=await _electron.launch({args:[root,'--disable-renderer-backgrounding','--disable-background-timer-throttling'],cwd:root,timeout:30000,env:{...process.env,STYK_USER_DATA_DIR:profile,
    STYK_LIBRARY_DIR:path.join(profile,'library'),STYK_BACKGROUND_WINDOW:'1',STYK_STARTUP_VIEW:'home',STYK_COURSE_TEST_ORIGIN:assets.origin}});
  await app.evaluate(({dialog},filePath)=>{
    dialog.showMessageBox=async()=>({response:1});
    dialog.showSaveDialog=async()=>({canceled:false,filePath});
  },path.join(dir,'personal-backup.styk'));
  await ready(await app.firstWindow());await login(true);
  }
  await desktop();await openFile(lesson);await saved();assert.equal(await fps(18),18);
  await edit(20);await saved();
  step('Desktop intentionally seals an offline edit. Restart and recover as a new project');
  await p.evaluate(()=>{
    const real=window.fetch;
    window.fetch=(url,args)=>String(url).startsWith('/courses/v1/')&&args?.method==='PUT'
      ? Promise.reject(new TypeError('Test disconnected')):real(url,args);
  });
  await edit(21);await button('offline').waitFor({timeout:18000});
  step('Download while offline');await click('offline');await click('download');await confirm('download');
  await loc('.course-dialog').waitFor({state:'detached'});
  assert.equal((await readFile(path.join(dir,'personal-backup.styk'))).subarray(0,4).toString(),'STYK');
  assert.equal(await p.evaluate(()=>styk.editor.dirty),true);
  step('Keep encrypted local draft and leave');await click('offline');await click('leaveDraft');await confirm('leaveDraft');await button('enter').waitFor();
  step('Close offline profile and launch recovery');assert.equal(await p.evaluate(()=>styk.editor.dirty),false);await app.close();app=null;
  await desktop();await confirm('recovery');await saved();assert.equal(await fps(21),21);
  await logout();
  step('Desktop profile keeps stable login and teacher continues after the web batch');
  await login(11);await loc('.cd-me').filter({hasText:'Marta R.'}).waitFor();
  await renameStudent('Marta Rossi');await create('Esercizio personale');await edit(16);await saved();await logout();
  await login();await click('students');
  await loc('.cd-student[data-account=studente11]').filter({hasText:'Marta Rossi'}).waitFor();
  await addBatch(2,16);
  step('Teacher suspends, restores and retires a synthetic student on desktop');
  const accountRow=loc('[data-account=studente11]');
  await accountRow.click();await pane('suspend');await pane('confirm');
  await accountRow.click();await pane('resumeAccess');await pane('confirm');
  await accountRow.click();await pane('deleteStudent');
  await loc('.cd-impact').waitFor();
  assert.deepEqual((await loc('.cd-impact dd').allTextContents()).slice(0,2),['1','2']);
  await noDialogs();await widthFits();await capture('students-delete-confirm');
  const remove=loc('.cd-pane [data-course=confirmDelete]');
  assert(await remove.isDisabled());
  await input('typeUsername','Marta Rossi');assert(await remove.isDisabled());
  await input('typeUsername','studente11');assert(await remove.isEnabled());
  await pane('confirmDelete');await accountRow.waitFor({state:'hidden'});
  await button('logout').waitFor();
  assert.equal(await loc('.cd-cleanup').count(),0);
  await logout();await app.close();app=null;
  step('Fresh browser receives desktop save. Offline log-out is guarded');
  await web();await login(true);
  await openFile(lesson);
  await saved();assert.equal(await fps(20),20);
  offline=true;await edit(22);await button('offline').waitFor({timeout:18000});
  await click('logout');await confirm('logout');await button('retry').waitFor();
  assert.equal(await p.evaluate(()=>styk.editor.dirty),true);
  offline=false;await click('retry');await saved();
  step('Two real sessions keep both versions after a stale save');
  const stale=p;await web();await login(true);await openFile(lesson);await saved();assert.equal(await fps(22),22);
  await edit(24);await saved();await logout();await p.close();
  p=stale;await edit(26);await button('conflict').waitFor({timeout:18000});
  await click('conflict');await click('fork');await confirm('fork');await saved();
  assert.equal(await fps(26),26);await logout();await login(true);
  await openFile(lesson);
  await saved();assert.equal(await fps(24),24);
  step('Version restore appends history. Trash and restore use inline controls');
  await click('saved');await fold(-1);
  await loc('.cd-pane [data-course=restore]').first().click();await pane('confirm');
  await loc('.cd-alert:visible').first().waitFor();await noDialogs();
  await openFile(lesson);await saved();assert.equal(await fps(22),22);
  await click('saved');await loc('.cd-pane [data-course=rename]').waitFor();
  assert.equal(await loc('.cd-pane [data-course=archive]').count(),0);
  assert.equal(await loc('.cd-nav [data-course=trash]').count(),0);await logout();
  step('Teacher alone archives and restores a student cloud file');
  await login();await info(lesson);await pane('archive');await pane('confirm');
  await file(lesson).waitFor({state:'hidden'});await click('trash');
  await openFile(lesson);await pane('restore');await file(lesson).waitFor({state:'hidden'});
  await click('allFiles');await file(lesson).waitFor();await noDialogs();await logout();await login(true);await file(lesson).waitFor();
  step('Import a native project into a personal folder');
  const picker=p.waitForEvent('filechooser');await click('importStyk');
  await (await picker).setFiles(path.join(dir,'personal-backup.styk'));
  await saved();assert.equal(await fps(21),21);await logout();
  assert.deepEqual(errors,[]);
  console.log('PASS course: native Home + editor, desktop/browser, groups and isolation, notes, batches, forced password setup/reset, suspended and retired users, display names, staff-only trash, submissions, offline recovery, conflicts and sign-out.');
}catch(error){
  if(p&&!p.isClosed()){
    if(!await loc('.course-once').count()&&stage!=='Teacher issues a one-time generated credential')await capture('course-failure').catch(()=>{});
    console.log('UI state:',await p.evaluate(()=>({buttons:[...document.querySelectorAll('[data-course]')].map(b=>b.dataset.course),
      error:document.querySelector('.course-dialog [role=alert], .cd-alert:not([hidden])')?.textContent,
      ready:Boolean(window.styk?.ready),dirty:window.styk?.editor?.dirty,dialogs:[...document.querySelectorAll('dialog[open]')].map(d=>d.id)})).catch(()=>null));
  }
  console.error('Stage:',stage,'page errors:',errors.slice(0,3));throw error;
}finally{
  if(app)await app.evaluate(({BrowserWindow})=>{for(const win of BrowserWindow.getAllWindows())win.destroy();}).catch(()=>{});
  await app?.close().catch(()=>{});await browser?.close();await assets?.stop();
}
