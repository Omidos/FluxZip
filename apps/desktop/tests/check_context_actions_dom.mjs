import assert from 'node:assert/strict';
import path from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import {mkdtempSync,rmSync,readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
// Optional local test harness dependency; does not add a production package.
// Set FLUXFILES_HAPPY_DOM_MODULE to the installed package's index.js path.
const {Window}=await import(process.env.FLUXFILES_HAPPY_DOM_MODULE?pathToFileURL(process.env.FLUXFILES_HAPPY_DOM_MODULE).href:'happy-dom');
const app=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const temp=mkdtempSync(path.join(tmpdir(),'fluxfiles-nav-dom-'));
process.on('exit',()=>rmSync(temp,{recursive:true,force:true}));
const { build }=await import(pathToFileURL(path.join(app,'node_modules/esbuild/lib/main.js')).href);
const win=new Window({url:'http://localhost/'});
for(const k of ['window','document','navigator','localStorage','HTMLElement','HTMLInputElement','HTMLSelectElement','HTMLDialogElement','Event','CustomEvent','MouseEvent','KeyboardEvent','MutationObserver','getComputedStyle']) {
 const value=k==='window'?win:win[k];Object.defineProperty(globalThis,k,{value:typeof value==='function'&&k==='getComputedStyle'?value.bind(win):value,writable:true,configurable:true});
}
win.requestAnimationFrame=cb=>setTimeout(cb,0);globalThis.requestAnimationFrame=win.requestAnimationFrame;globalThis.IS_REACT_ACT_ENVIRONMENT=true;
if(!win.HTMLDialogElement.prototype.showModal)win.HTMLDialogElement.prototype.showModal=function(){this.setAttribute('open','')};
if(!win.HTMLDialogElement.prototype.close)win.HTMLDialogElement.prototype.close=function(){this.removeAttribute('open')};
window.calls=[];let next=0;let pickResult=null;let denyDestination=false;const opened=[];
const folder=(raw)=>{const dir=raw==='/fixture/dest'||raw==='documents'?'/fixture/dest':'/fixture/source';const names=dir==='/fixture/source'?['alpha.txt','beta.txt','archive.zip']:[];return {path:dir,parent:'/fixture',access:!denyDestination||dir!=='/fixture/dest',api:0,entries:names.map(name=>({name,path:dir+'/'+name,isDir:false,sizeBytes:4,fileCount:1}))}};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'browse_files':return folder(args.path);
 case 'list_file_locations':case 'list_quick_locations':return [];
 case 'plugin:dialog|open':return pickResult;
 case 'manage_file':return args.path;
 case 'plugin:event|listen':return ++next;
 case 'archive_vfs_index':return {entries:[],format:'zip',encrypted:false};
 default:return null;
 }
}};
const out=path.join(temp,'bundled.mjs');await build({stdin:{contents:`export {Files} from './src/components/Files.tsx';export {default as React} from 'react';export {createRoot} from 'react-dom/client';export {act} from 'react';`,resolveDir:app,sourcefile:'fixture.tsx'},bundle:true,format:'esm',platform:'browser',outfile:out,loader:{'.css':'empty','.svg':'empty'},plugins:[{name:'skip-pdf-assets',setup(b){b.onResolve({filter:/\?url$/},()=>({path:'asset',namespace:'empty'}));b.onLoad({filter:/.*/,namespace:'empty'},()=>({contents:'export default "";',loader:'js'}));}}],define:{'process.env.NODE_ENV':'"development"'}});
const {Files,React,createRoot,act}=await import(pathToFileURL(out));const rootEl=document.createElement('div');document.body.appendChild(rootEl);const root=createRoot(rootEl);
const props={sv:false,mode:'browse',fullFormats:true,startPreference:'files',onStartPreferenceChange:()=>{},close:()=>{},add:paths=>opened.push({add:paths}),open:p=>opened.push({open:p}),extract:p=>opened.push({extract:p}),system:()=>{}};
const settle=async()=>{await new Promise(r=>setTimeout(r,25));};
const button=(text,selector='button')=>{let b=[...document.querySelectorAll(selector)].find(x=>x.textContent.trim()===text);assert.ok(b,'Missing '+text+' '+document.body.textContent);return b;};
const click=async(el,mods={})=>{await act(async()=>{el.dispatchEvent(new win.MouseEvent('click',{bubbles:true,button:0,...mods}));await settle()})};
const key=async(el,key,mods={})=>{const event=new win.KeyboardEvent('keydown',{bubbles:true,cancelable:true,key,...mods});await act(async()=>{el.dispatchEvent(event);await settle()});return event.defaultPrevented;};
const row=name=>{const el=document.querySelector(`.native-name[title="${name}"]`)?.closest('.file-entry');assert.ok(el);return el};
const context=()=>document.querySelector('.native-context');
const menuItem=text=>button(text,'.native-context [role=menuitem]');
const openMenu=async(name)=>{const el=row(name);await act(async()=>el.focus());await key(el,'F10',{shiftKey:true});assert.ok(context());return el};
await act(async()=>{root.render(React.createElement(React.StrictMode,null,React.createElement(Files,props)));await settle()});
// With alpha selected, keyboard focus on beta must address beta, never alpha.
await click(row('alpha.txt'));await act(async()=>row('beta.txt').focus());
assert.equal(await key(row('beta.txt'),'Enter'),true);
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').at(-1)?.args.path,'/fixture/source/beta.txt');
assert.equal(row('beta.txt').getAttribute('aria-pressed'),'true');assert.equal(row('alpha.txt').getAttribute('aria-pressed'),'false');
// Modified row activation should not bubble to stale selected-row fallback.
await click(row('alpha.txt'));await act(async()=>row('beta.txt').focus());
const openedModifiedBefore=window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length;
await key(row('beta.txt'),'Enter',{ctrlKey:true});
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedModifiedBefore,'Ctrl+Enter must not invoke stale selected alpha through pane fallback');
await key(row('beta.txt'),' ',{ctrlKey:true});assert.equal(document.querySelector('.native-quick-look'),null,'Ctrl+Space must not preview stale selected alpha');
// Modifiers on the pane background likewise never activate a selection.
const pane=document.querySelector('.native-pane');await act(async()=>pane.focus());
for(const mods of [{ctrlKey:true},{metaKey:true},{altKey:true},{shiftKey:true}]){await key(pane,'Enter',mods);await key(pane,' ',mods);}
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedModifiedBefore);assert.equal(document.querySelector('.native-quick-look'),null);
// Unmodified pane-level activation still targets its explicit selection.
assert.equal(await key(pane,'Enter'),true);assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').at(-1)?.args.path,'/fixture/source/alpha.txt');
assert.equal(await key(pane,' '),true);assert.equal(window.calls.filter(c=>c.cmd==='quick_look').at(-1)?.args.path,'/fixture/source/alpha.txt');
await click(document.querySelector('.native-quick-look [aria-label="Close"]'));
// Buttons in the pane retain normal Enter/Space activation (e.g. sorting).
if(!document.querySelector('.native-column-header'))await click(document.querySelector('[aria-label="List"]'));
await click(row('alpha.txt'));const sortName=button('Name','.native-column-header button');await act(async()=>sortName.focus());
const openedBefore=window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length;
assert.equal(await key(sortName,'Enter'),false);assert.equal(await key(sortName,' '),false);
assert.equal(window.calls.filter(c=>c.cmd==='plugin:opener|open_path').length,openedBefore);
assert.equal(document.querySelector('.native-quick-look'),null);
// Space previews the focused file, distinct from an older selection.
await act(async()=>row('beta.txt').focus());assert.equal(await key(row('beta.txt'),' '),true);
assert.equal(window.calls.filter(c=>c.cmd==='quick_look').at(-1)?.args.path,'/fixture/source/beta.txt');
await click(document.querySelector('.native-quick-look [aria-label="Close"]'));
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});
assert.equal(document.querySelectorAll('.native-entry.selected').length,2);
let origin=await openMenu('beta.txt');
assert.equal(document.activeElement,menuItem('Open'));
await key(document.activeElement,'ArrowDown');assert.equal(document.activeElement,menuItem('Quick Look'));
await key(document.activeElement,'End');assert.equal(document.activeElement,menuItem('Close'));
await key(document.activeElement,'Home');assert.equal(document.activeElement,menuItem('Open'));
await key(document.activeElement,'Escape');assert.equal(context(),null);assert.equal(document.activeElement,origin);
await openMenu('beta.txt');const copy=menuItem('Copy');await act(async()=>copy.focus());await key(copy,'Enter');assert.equal(opened.length,0);assert.ok(!document.querySelector('.native-quick-look'));
await click(copy);assert.equal(context(),null);assert.equal(document.activeElement,origin);
await click(document.querySelector('[aria-label="Paste"]'));let dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('(1/2)'));
await click(button('Copy','.native-manage-dialog button'));
const copies=window.calls.filter(c=>c.cmd==='manage_file'&&c.args.action==='copy');assert.deepEqual(copies.map(c=>c.args.path).sort(),['/fixture/source/alpha.txt','/fixture/source/beta.txt']);assert.ok(copies.every(c=>c.args.policy==='error'));
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});await openMenu('alpha.txt');pickResult=null;await click(menuItem('Copy to…'));assert.equal(context(),null);assert.equal(document.querySelector('.native-manage-dialog'),null);
await openMenu('alpha.txt');pickResult='/fixture/dest';await click(menuItem('Move to…'));dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest')&&dialog.textContent.includes('(1/2)'),document.body.textContent);await click(button('Cancel','.native-manage-dialog button'));assert.equal(window.calls.filter(c=>c.cmd==='manage_file'&&c.args.action==='move').length,0);
await openMenu('alpha.txt');await click(menuItem('Cut'));await click(document.querySelector('[aria-label="Paste"]'));dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('(1/2)'));await click(button('Cancel','.native-manage-dialog button'));
await openMenu('alpha.txt');await click(menuItem('Compress…'));assert.deepEqual(opened.at(-1),{add:['/fixture/source/alpha.txt','/fixture/source/beta.txt']});
await act(async()=>root.unmount());
// Independent layout regression: keyboard steps and announced width match the
// effective CSS width, not an inaccessible desktop preference above its cap.
const viewport=async(width)=>{await act(async()=>{win.happyDOM.setViewport({width,height:800});win.dispatchEvent(new win.Event('resize'));await settle()})};
await viewport(850);localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
// The DOM harness has no layout engine. Feed measured pane widths through the
// exact ResizeObserver callback; CSS tracks are tested separately below.
const observers=new Set();globalThis.ResizeObserver=class {
 constructor(callback){this.callback=callback;this.nodes=new Set();observers.add(this)}
 observe(node){this.nodes.add(node)}
 disconnect(){this.nodes.clear();observers.delete(this)}
};
const responsive=createRoot(rootEl);await act(async()=>{responsive.render(React.createElement(Files,props));await settle()});
const measured=async(left,right)=>{const actual=[...document.querySelectorAll('.native-pane')];for(const [i,pane] of actual.entries())pane.getBoundingClientRect=()=>({width:i===0?left:right});await act(async()=>{for(const observer of observers)observer.callback([],observer);await settle()})};
const columns=()=>[...document.querySelectorAll('.native-pane')].map(p=>p.getAttribute('data-pane-columns'));
await measured(133,399);assert.deepEqual(columns(),['name','date']);
await measured(205,615);assert.deepEqual(columns(),['name','full']);
await measured(236,390);assert.deepEqual(columns(),['size','size']);
await measured(391,560);assert.deepEqual(columns(),['date','date']);
await measured(561,125);assert.deepEqual(columns(),['full','name']);
assert.ok(document.querySelector('.native-pane .native-name[title="alpha.txt"] .file-art'));
// Load the production stylesheet into the same DOM engine. Fresh clones avoid
// Happy DOM's descendant computed-style cache on ancestor attribute changes.
const productionStyle=document.createElement('style');productionStyle.textContent=readFileSync(path.join(app,'src/styles.css'),'utf8');document.head.append(productionStyle);
const styleCases=[['name',99,'minmax(0,1fr)',[false,false,false]],['name',133,'minmax(0,1fr)',[false,false,false]],['name',205,'minmax(0,1fr)',[false,false,false]],['size',236,'minmax(0,1fr) 72px',[false,false,true]],['date',391,'minmax(0,1fr) 100px 72px',[true,false,true]],['full',561,'minmax(0,1fr) 120px 100px 100px',[true,true,true]]];
for(const platform of ['cutefish','windows','macos'])for(const [density,width,tracks,visible] of styleCases){
 const fixture=document.createElement('div');fixture.className=platform;
 const shell=document.createElement('div');shell.className='native-file-browser';fixture.append(shell);
 const content=document.createElement('div');content.className='native-content';shell.append(content);
 const pane=document.querySelector('.native-pane[data-pane-id="0"]').cloneNode(true);pane.setAttribute('data-pane-columns',density);content.append(pane);document.body.append(fixture);
 const expected=platform==='macos'&&density==='full'?'minmax(0,1fr) 120px 85px 100px':tracks;
 const row=pane.querySelector('.native-name[title="alpha.txt"]').closest('.file-entry');
 const style=(element)=>win.getComputedStyle(element);
 assert.equal(style(pane.querySelector('.native-column-header')).gridTemplateColumns,expected);
 assert.equal(style(row).gridTemplateColumns,expected);
 for(const [i,col] of ['native-date','native-type-col','native-size-col'].entries()){
  assert.equal(style(row.querySelector('.'+col)).display!=='none',visible[i]);
  assert.equal(style(pane.querySelector('.native-column-header .'+col)).display!=='none',visible[i]);
 }
 const fixed=[...expected.matchAll(/(\d+)px/g)].reduce((sum,m)=>sum+Number(m[1]),0);
 // Allow list/row gutters, borders and scrollbar before the 24px icon.
 assert.ok(width-fixed-(density==='name'?24:56)>=44,'positive filename plus icon budget');
 assert.ok(row.querySelector('.native-name .file-art'));
 fixture.remove();
}

await click(document.querySelector('[aria-label="Grid"]'));assert.ok(document.querySelector('.native-pane .file-grid .native-name[title="alpha.txt"] .file-art'));assert.deepEqual(columns(),['full','name']);
const gridShell=document.createElement('div');gridShell.className='native-file-browser';const gridContent=document.createElement('div');gridContent.className='native-content';gridShell.append(gridContent);const gridPane=document.querySelector('.native-pane[data-pane-id="0"]').cloneNode(true);gridPane.setAttribute('data-pane-columns','name');gridContent.append(gridPane);document.body.append(gridShell);
assert.equal(win.getComputedStyle(gridPane.querySelector('.native-file-list.file-grid')).gridTemplateColumns,'repeat(auto-fill,minmax(min(125px,100%),1fr))');
assert.equal(win.getComputedStyle(gridPane.querySelector('.file-grid .file-art')).maxWidth,'100%');gridShell.remove();productionStyle.remove();
await click(document.querySelector('[aria-label="List"]'));assert.ok(document.querySelector('.native-pane .native-file-list:not(.file-grid) .native-name[title="alpha.txt"] .file-art'));
const side=()=>document.querySelector('.native-layout-sidebar');
const sideWidth=()=>document.querySelector('.native-resizable-frame').style.getPropertyValue('--flux-sidebar');
await key(side(),'End');assert.equal(side().getAttribute('aria-valuemax'),'297');assert.equal(side().getAttribute('aria-valuenow'),'297');assert.equal(sideWidth(),'297px');
await key(side(),'ArrowLeft');assert.equal(side().getAttribute('aria-valuenow'),'285');assert.equal(sideWidth(),'285px');
assert.equal(JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry.sidebar,285);
let sideCapture=null;side().setPointerCapture=id=>{sideCapture=id};side().hasPointerCapture=id=>sideCapture===id;side().releasePointerCapture=()=>{sideCapture=null};
document.querySelector('.native-resizable-frame').getBoundingClientRect=()=>({left:0,width:850});
const sidePointer=async(type,x)=>{await act(async()=>{side().dispatchEvent(new win.PointerEvent(type,{bubbles:true,cancelable:true,pointerId:12,clientX:x,button:0}));await settle()})};
await sidePointer('pointerdown',290);await sidePointer('pointermove',1000);assert.equal(sideWidth(),'297px');assert.equal(side().getAttribute('aria-valuenow'),'297');await sidePointer('pointerup',1000);
await key(side(),'ArrowLeft');assert.equal(sideWidth(),'285px');
await viewport(641);assert.equal(side().getAttribute('aria-valuemax'),'224');assert.equal(side().getAttribute('aria-valuenow'),'224');assert.equal(sideWidth(),'224px');
assert.equal(JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry.sidebar,285,'resize does not overwrite desktop preference');
await viewport(1200);assert.equal(sideWidth(),'285px');await viewport(641);assert.equal(sideWidth(),'224px');
await key(side(),'ArrowLeft');assert.equal(side().getAttribute('aria-valuenow'),'212');assert.equal(sideWidth(),'212px');
await viewport(1200);assert.equal(side().getAttribute('aria-valuemax'),'360');assert.equal(side().getAttribute('aria-valuenow'),'212');
await viewport(640);assert.equal(document.querySelectorAll('.native-pane').length,2,"narrow viewport preserves both logical panes");
// The emulator does not evaluate media query layout reliably; inspect the
// exact breakpoint CSS declarations in addition to the live width state.
const {default:postcss}=await import(pathToFileURL(path.join(app,'node_modules/postcss/lib/postcss.mjs')).href);
const cssTree=postcss.parse(productionStyle.textContent);let hidden=false,automatic=false,stacked=false;
cssTree.walkAtRules('media',rule=>{if(rule.params.replace(/\s/g,'')!=='(max-width:640px)')return;rule.walkRules(r=>{r.walkDecls(d=>{if(r.selector.includes('.native-layout-sidebar')&&d.prop==='display'&&d.value==='none')hidden=true;if(r.selector.includes('.native-resizable-frame > .native-places')&&d.prop==='flex-basis'&&d.value==='auto')automatic=true;if(r.selector.includes('.native-split-content .browser-panes')&&d.prop==='flex-direction'&&d.value==='column')stacked=true;})})});
assert.ok(hidden&&automatic&&stacked,'640px CSS hides dividers, uses natural sidebar width and stacks panes');
await viewport(1200);assert.equal(sideWidth(),'212px');
await act(async()=>responsive.unmount());localStorage.removeItem('fluxfiles-file-layout-v1');
// Manual appearance changes defaults, without guessing from the platform.
localStorage.setItem('fluxzip-file-style','macos');localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:false,grid:false,activePane:0,places:[[null],[null]],selected:[0,0]}));
const manual=createRoot(rootEl);await act(async()=>{manual.render(React.createElement(Files,props));await settle()});
assert.equal(side().getAttribute('aria-valuenow'),'190');assert.equal(sideWidth(),'190px');
const stylePicker=document.querySelector('.native-style-picker select');
await act(async()=>{stylePicker.value='windows';stylePicker.dispatchEvent(new win.Event('change',{bubbles:true}));await settle()});
assert.equal(side().getAttribute('aria-valuenow'),'214');assert.equal(sideWidth(),'214px');
await viewport(850);assert.equal(side().getAttribute('aria-valuenow'),'165');assert.equal(sideWidth(),'165px');
await viewport(1200);assert.equal(sideWidth(),'214px');
// Existing list/grid mode retains filename and glyph DOM and no duplicated rows.
assert.ok(document.querySelector('.native-file-list:not(.file-grid) .native-name .file-art'));
await click(document.querySelector('[aria-label="Grid"]'));
assert.ok(document.querySelector('.native-file-list.file-grid .native-name .file-art'));
assert.equal(document.querySelectorAll('.native-name[title="alpha.txt"]').length,1);
await click(document.querySelector('[aria-label="List"]'));
assert.ok(document.querySelector('.native-file-list:not(.file-grid) .native-name .file-art'));
await act(async()=>manual.unmount());assert.equal(observers.size,0);delete globalThis.ResizeObserver;localStorage.removeItem('fluxfiles-file-layout-v1');localStorage.removeItem('fluxzip-file-style');
// Exact F5/F6 dual-pane destination and refresh of both local views.
localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
const dual=createRoot(rootEl);await act(async()=>{dual.render(React.createElement(Files,props));await settle()});
const panes=[...document.querySelectorAll('.native-pane')];assert.equal(panes.length,2);
assert.equal(panes[0].getAttribute('aria-label'),'Left files');assert.equal(panes[1].getAttribute('aria-label'),'Right files');
await act(async()=>panes[0].focus());assert.equal(await key(panes[0],'Tab'),false);assert.equal(document.activeElement,panes[0]);
assert.equal(await key(panes[0],'Tab',{shiftKey:true}),false);assert.equal(await key(panes[1],'Tab'),false);
await click(row('alpha.txt'));await click(row('beta.txt'),{ctrlKey:true});
await key(row('alpha.txt'),'F5');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest')&&dialog.textContent.includes('(1/2)'),document.body.textContent);
const before=window.calls.length;await click(button('Copy','.native-manage-dialog button'));
const refresh=window.calls.slice(before).filter(c=>c.cmd==='browse_files').map(c=>c.args.path);assert.ok(refresh.includes('/fixture/source')&&refresh.includes('/fixture/dest'),refresh);
await click(row('alpha.txt'));await key(row('alpha.txt'),'F6');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog.textContent.includes('/fixture/dest')&&dialog.textContent.includes('Move'));await click(button('Cancel','.native-manage-dialog button'));
// A visual swap never reloads folders or changes native command targets.
const splitBar=document.querySelector('.native-pane-swap-bar');
const swap=splitBar.querySelector('[aria-label="Swap file panes"]');
assert.ok(swap);const beforeSwap=window.calls.length;await click(swap);
const swappedPanes=[...document.querySelectorAll('.native-pane')];
assert.equal(swappedPanes[0],panes[1]);assert.equal(swappedPanes[1],panes[0]);
assert.equal(swappedPanes[0].getAttribute('aria-label'),'Left files');assert.equal(swappedPanes[1].getAttribute('aria-label'),'Right files');
assert.equal(window.calls.slice(beforeSwap).filter(c=>c.cmd==='browse_files'||c.cmd==='manage_file').length,0);
await click(row('alpha.txt'));await key(row('alpha.txt'),'F5');dialog=document.querySelector('.native-manage-dialog');assert.ok(dialog?.textContent.includes('/fixture/dest'));await click(button('Cancel','.native-manage-dialog button'));
const divider=document.querySelector('.native-layout-split');const sidebarDivider=document.querySelector('.native-layout-sidebar');
assert.equal(divider.getAttribute('aria-valuenow'),'50');
await key(divider,'ArrowRight');assert.equal(divider.getAttribute('aria-valuenow'),'55');
await key(divider,'End');assert.equal(divider.getAttribute('aria-valuenow'),'75');
await key(divider,'Home');assert.equal(divider.getAttribute('aria-valuenow'),'25');
await key(sidebarDivider,'End');assert.equal(sidebarDivider.getAttribute('aria-valuenow'),'360');
const savedGeometry=JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry;
assert.deepEqual(savedGeometry,{swapped:true,split:25,sidebar:360});
assert.equal(document.querySelector('.native-content').style.getPropertyValue('--flux-pane-left'),'25fr');
// Exercise actual JSX handlers with a synthetic pointer capture and fixed CSS box.
// This does not claim graphical pointer/viewport verification in native WebKit.
let capture=null;divider.setPointerCapture=id=>{capture=id};divider.hasPointerCapture=id=>capture===id;divider.releasePointerCapture=()=>{capture=null};
document.querySelector('.browser-panes').getBoundingClientRect=()=>({left:100,width:810});
const pointer=async (type,x,id=7)=>{await act(async()=>{divider.dispatchEvent(new win.PointerEvent(type,{bubbles:true,cancelable:true,pointerId:id,clientX:x,button:0}));await settle()})};
await pointer('pointerdown',305);assert.equal(capture,7);
await pointer('pointermove',625,8);assert.equal(divider.getAttribute('aria-valuenow'),'25','unrelated pointer ignored');
await pointer('pointermove',585);assert.equal(divider.getAttribute('aria-valuenow'),'60');
await pointer('pointerup',585);assert.equal(capture,null);
await pointer('pointermove',800);assert.equal(divider.getAttribute('aria-valuenow'),'60','released drag cannot resize');
await pointer('pointerdown',585);await pointer('pointercancel',585);await pointer('pointermove',100);assert.equal(divider.getAttribute('aria-valuenow'),'60','cancelled drag cannot resize');
assert.deepEqual(JSON.parse(localStorage.getItem('fluxfiles-file-layout-v1')).geometry,{swapped:true,split:60,sidebar:360});


await act(async()=>dual.unmount());
// Remount restores visual geometry but preserves logical pane identity.
const restoredDual=createRoot(rootEl);await act(async()=>{restoredDual.render(React.createElement(Files,props));await settle()});
assert.deepEqual([...document.querySelectorAll('.native-pane')].map(p=>p.getAttribute('data-pane-id')),['1','0']);
assert.equal(document.querySelector('.native-layout-split').getAttribute('aria-valuenow'),'60');
await act(async()=>restoredDual.unmount());
denyDestination=true;localStorage.setItem('fluxfiles-file-layout-v1',JSON.stringify({dual:true,grid:false,activePane:0,places:[[null],['documents']],selected:[0,0]}));
const denied=createRoot(rootEl);await act(async()=>{denied.render(React.createElement(Files,props));await settle()});await click(row('alpha.txt'));await key(row('alpha.txt'),'F5');
assert.equal(document.querySelector('.native-manage-dialog'),null);assert.ok(document.body.textContent.includes('accessible destination'));
await act(async()=>denied.unmount());denyDestination=false;
localStorage.removeItem('fluxfiles-file-layout-v1');
// The compression chooser cannot trigger file-manager mutation shortcuts.
const second=createRoot(rootEl);await act(async()=>{second.render(React.createElement(Files,{...props,mode:'compress'}));await settle()});await click(row('alpha.txt'));const el=row('alpha.txt');await key(el,'F2');await key(el,'Delete');await key(el,'c',{ctrlKey:true});await key(el,'v',{ctrlKey:true});assert.equal(document.querySelector('.native-manage-dialog'),null);assert.equal(document.querySelector('.native-batch-rename'),null);
await act(async()=>second.unmount());
console.log('PASS actual React context UI: focused row Enter/Space, modifier-safe fallback, native buttons, normal Tab, distinct dual panes, focus/menu keyboard routing, multi-copy/cut selection, cancellation, archive action selection, dual-pane F5/F6 and refresh, visual swap, bounded keyboard/pointer resizing, effective sidebar ARIA/appearance/viewport, measured per-pane List/Grid columns and CSS cascade, remount persistence, chooser mutation shortcuts blocked.');win.close();process.exit(0);
