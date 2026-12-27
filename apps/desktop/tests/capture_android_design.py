"""Capture real React/Qt-rendered Android UI screens with synthetic IPC data.
No underlying Android filesystem or zip operation is performed by this mock.
"""
import json, os, subprocess, sys,time
from pathlib import Path
from PySide6.QtCore import QEventLoop,QTimer,QUrl
from PySide6.QtWidgets import QApplication
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWebEngineCore import QWebEngineScript
app=QApplication([])
root=Path(__file__).resolve().parents[1]
out=Path(sys.argv[1]).resolve();out.mkdir(parents=True,exist_ok=True)
port=os.getenv("FLUX_PORT","4182")
server=subprocess.Popen([sys.executable,"-m","http.server",port,"--bind","127.0.0.1"],cwd=root/"dist",stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
def wait(ms):
    loop=QEventLoop();QTimer.singleShot(ms,loop.quit);loop.exec()
def js(view,src):
    loop=QEventLoop();out=[];view.page().runJavaScript(src,lambda val:(out.append(val),loop.quit()));QTimer.singleShot(8000,loop.quit);loop.exec();return out[0] if out else None
def click(view,selector):
    assert js(view,f"!!document.querySelector({json.dumps(selector)})"),selector
    js(view,f"document.querySelector({json.dumps(selector)}).click()");wait(200)
def textclick(view,text,selector="button"):
    expr=f"Array.from(document.querySelectorAll({json.dumps(selector)})).find(e=>e.innerText.includes({json.dumps(text)})&&e.getClientRects().length&&!e.disabled)"
    assert js(view,f"!!({expr})"),(text,js(view,"document.body.innerText"))
    js(view,f"({expr}).click()");wait(220)
def screenshot(view,name):
    wait(180)
    # Check layout: scrollable content may overflow vertically by design, but the viewport must not overflow horizontally.
    geometry=json.loads(js(view,"JSON.stringify({w:innerWidth,h:innerHeight,documentWidth:document.documentElement.scrollWidth})"))
    assert geometry['documentWidth']<=geometry['w']+1,(name,geometry)
    view.grab().save(str(out/(name+'.png')))
    audit=js(view,(root/'tests/android_geometry.js').read_text()); (out/(name+'.json')).write_text(audit)
    print('AUDIT',name,len(json.loads(audit)['issues']),flush=True)
    if os.getenv('FLUX_STRICT')=='1': assert not json.loads(audit)['issues'], (name,json.loads(audit)['issues'][:5])
    print('CAPTURE',name,geometry,flush=True)
mock=QWebEngineScript();mock.setName('Synthetic Android complete design');mock.setInjectionPoint(QWebEngineScript.DocumentCreation);mock.setWorldId(QWebEngineScript.MainWorld)
mock.setSourceCode('''
window.mockAccess=true;window.mockMode='normal';window.calls=[];window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
const dir="/storage/emulated/0/Download";
const names=["Dokument 2026","FluxZip-0.4.0-android-arm64.apk","backup-2026-12-27.zip","budget.xlsx","dokument.pdf","bild.jpg","film.mp4","musik.mp3","anteckningar.md","rapport-ångström och 2026.txt",...Array.from({length:11},(_,i)=>`sample-${i+10}.txt`)];
const entries=names.map((name,i)=>({path:dir+"/"+name,name,isDir:i===0,childCount:i===0?8:null,fileCount:i?1:0,sizeBytes:i?i*1048576:0,modified:"2026-12-27T09:00:00Z"}));
const archiveEntries=[{path:"Dokument 2026/",is_dir:true,uncompressed_size:0,compressed_size:0,modified:null,crc32:null,encrypted:false,method:"Store",has_block_index:false},{path:"Dokument 2026/Årsrapport 2026.pdf",is_dir:false,uncompressed_size:8672200,compressed_size:3121024,modified:"2026-12-27T09:00:00Z",crc32:1,encrypted:false,method:"Deflate",has_block_index:true},{path:"budget.xlsx",is_dir:false,uncompressed_size:1472420,compressed_size:865222,modified:null,crc32:1,encrypted:false,method:"Deflate",has_block_index:false},{path:"bild.jpg",is_dir:false,uncompressed_size:832119,compressed_size:74200,modified:null,crc32:1,encrypted:false,method:"Deflate",has_block_index:false}];
let id=0;const callbacks={},eventHandlers={};window.__TAURI_INTERNALS__={transformCallback:(cb)=>{callbacks[++id]=cb;return id;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{calls.push({cmd,args}); switch(cmd) {
case "plugin:event|listen":eventHandlers[args.event]=callbacks[args.handler];return args.handler;
case "plugin:event|unlisten":delete eventHandlers[args.event];return;
case "get_system_info":return {version:"0.4.0",cpuCores:8,hasSevenzip:false,sevenzipPath:null,os:"android"};
case "get_android_palette":return {light:{primary:"#6750a4", "on-primary":"#ffffff", container:"#eaddff", "on-container":"#21005d",surface:"#fffbfe", "surface-low":"#f7f2fa", "surface-high":"#ece6f0", "on-surface":"#1d1b20", "on-variant":"#49454f"},dark:{primary:"#d0bcff", "on-primary":"#381e72",container:"#4f378b", "on-container":"#eaddff",surface:"#141218", "surface-low":"#1d1b20", "surface-high":"#2b2930", "on-surface":"#e6e1e5", "on-variant":"#cac4d0"}};
case "get_storage_access":return window.mockAccess;
case "request_storage_access":window.mockAccess=true;return;
case "browse_files":return {path:window.mockAccess?dir:"",parent:window.mockAccess?"/storage/emulated/0":null,entries:window.mockAccess?entries:[],access:window.mockAccess,allFilesAccess:window.mockAccess,api:35};
case "inspect_inputs":return args.paths.map(path=>{const e=entries.find(x=>x.path===path);return e?{...e,sizeBytes:e.isDir?12872000:e.sizeBytes,fileCount:e.isDir?8:1}:{path,name:path.split("/").pop(),isDir:true,fileCount:3,sizeBytes:12872000}});
case "pick_documents":return args.kind==="destination"?["tree/mock/Projekt"]:[dir+"/backup-2026-12-27.zip"];
case "list_archive":if(window.mockMode==='password'&&!args.password)throw {code:'password_required',message:'Password required'};return {path:args.path,format:"zip",engine:"fluxzip-zip",encrypted:window.mockMode==='password',total_uncompressed:10976739,total_compressed:4060446,entries:archiveEntries};
case "start_compress":eventHandlers['fluxzip:progress']?.({event:'fluxzip:progress',payload:{phase:'compress',bytes_processed:8238080,total_bytes:12872000,compressed_bytes:3080000,files_processed:5,total_files:9,current_entry:'Dokument 2026/Årsrapport 2026.pdf',speed_bytes_per_sec:32700000,eta_seconds:0.4,percent:64,engine:'fluxzip-zip',blocks_completed:41,blocks_total:64}});await new Promise(r=>setTimeout(r,1600));if(window.mockMode==='error')throw {code:'io_error',message:'Destinationen är skrivskyddad. Välj en annan mapp.'};return {engine:"fluxzip-zip",format:"zip",input_bytes:12872000,output_bytes:4807600,files_count:9,directories_count:1,elapsed_ms:380,speed_bytes_per_sec:33873684,ratio_percent:37.35,output_paths:[dir+"/backup-2026-12-27.zip"]};
case "start_extract":await new Promise(r=>setTimeout(r,900));return {engine:"fluxzip-zip",format:"zip",input_bytes:4807600,output_bytes:12872000,files_count:9,directories_count:1,elapsed_ms:280,speed_bytes_per_sec:45971428,ratio_percent:37.35,output_paths:[dir+"/backup-2026-12-27"]};
case "test_archive":return {engine:"fluxzip-zip",format:"zip",input_bytes:4807600,output_bytes:12872000,files_count:9,directories_count:1,elapsed_ms:110,speed_bytes_per_sec:117018181,ratio_percent:37.35,output_paths:[]};
default:return 1;}}};
''')
def make(theme='light'):
    view=QWebEngineView();view.resize(*map(int,os.getenv('FLUX_VIEWPORT','393x851').split('x')));view.page().profile().setHttpUserAgent('Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Chrome/123.0.0.0 Mobile Safari/537.36');view.page().scripts().insert(mock);view.show();view.setUrl(QUrl(f'http://127.0.0.1:{port}/?lang=sv&theme={theme}'));wait(900);return view
try:
    time.sleep(.4);v=make();screenshot(v,'01-start')
    textclick(v,'Mina filer','.md-home button');screenshot(v,'02-filhanterare')
    click(v,'button[aria-label="Sök"]');js(v,"(()=>{const e=document.querySelector('input[aria-label=\"Sök här\"]');const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(e,'budget');e.dispatchEvent(new Event('input',{bubbles:true}));})()");screenshot(v,'20-sok');click(v,'button[aria-label="Stäng sökning"]');click(v,'button[aria-label="Alternativ"]');textclick(v,'Rutnätsvy','.mobile-file-menu button');screenshot(v,'21-rutnat');click(v,'button[aria-label="Alternativ"]');textclick(v,'Listvy','.mobile-file-menu button')
    click(v,'button[aria-label="Lagringsplatser"]');screenshot(v,'24-lagringsplatser');click(v,'button[aria-label="Stäng alternativ"]');click(v,'button[aria-label="Alternativ"]');textclick(v,'Ange sökväg','.mobile-file-menu button');screenshot(v,'25-sokvag');js(v,"window.dispatchEvent(new Event('fluxzip:fileBack',{cancelable:true}))");wait(200);click(v,'button[aria-label="Åtgärder för backup-2026-12-27.zip"]');screenshot(v,'26-filens-atgarder');click(v,'button[aria-label="Åtgärder för backup-2026-12-27.zip"]');click(v,'button[aria-label="Alternativ"]');screenshot(v,'03-alternativ');textclick(v,'Markera filer','.mobile-file-menu button');click(v,'input[aria-label="Markera budget.xlsx"]');click(v,'input[aria-label="Markera Dokument 2026"]');screenshot(v,'04-markering');click(v,'button[aria-label="Stäng"]')
    textclick(v,'Skapa arkiv','.md-home button');screenshot(v,'05-komprimering-format');textclick(v,'ZIP · Snabb & kompatibel','[role=radio]');click(v,'input[aria-label="Markera Dokument 2026"]');click(v,'input[aria-label="Markera budget.xlsx"]');textclick(v,'Lägg till (2)');screenshot(v,'06-komprimering-filer');textclick(v,'Nästa');screenshot(v,'07-komprimering-installningar');textclick(v,'Avancerade inställningar');assert not js(v,"document.querySelector('#comp-vol').getClientRects().length");assert not js(v,"document.querySelector('#comp-overwrite').getClientRects().length");js(v,"document.querySelector('.wizard-content').scrollTop=300");wait(100);screenshot(v,'08-avancerat');js(v,"document.querySelector('.wizard-content').scrollTop=0");wait(100)
    textclick(v,'Komprimera nu');screenshot(v,'09-forlopp');wait(1800);screenshot(v,'10-resultat');textclick(v,'Jämför tiden','summary');js(v,"document.querySelector('.md-operation-content').scrollTop=900");screenshot(v,'22-jamforelse');textclick(v,'Jämför tiden','summary');textclick(v,'Visa arkiv');screenshot(v,'11-arkivinnehall');click(v,'.md-archive-entry');screenshot(v,'27-arkivdetaljer');click(v,'.md-archive-entry');click(v,'button[aria-label="Alternativ"]');screenshot(v,'28-arkivmeny');click(v,'button[aria-label="Stäng alternativ"]');click(v,'button[aria-label="Markera budget.xlsx"]');screenshot(v,'29-arkivmarkering');textclick(v,'Rensa','.md-bottom-actions button');textclick(v,'Packa upp allt');screenshot(v,'12-valj-destination');textclick(v,'Packa upp','dialog[open] .btn.primary');wait(1200);screenshot(v,'13-uppackning-klar');textclick(v,'Klar','.md-operation-actions button')
    click(v,'button[aria-label="Inställningar"]');screenshot(v,'14-appinstallningar');click(v,'input[role="switch"]');screenshot(v,'30-systemfarger');assert js(v,"getComputedStyle(document.querySelector('.android')).getPropertyValue('--md-primary').trim()")=='#6750a4';click(v,'input[role="switch"]')
    # Select dark via the actual radio control and capture both browser and home.
    textclick(v,'Mörkt','label.md-radio-row');wait(200);screenshot(v,'15-morkt-installningar');click(v,'dialog[open] button[aria-label="Tillbaka"]');screenshot(v,'16-morkt-start');textclick(v,'Mina filer','.md-home button');screenshot(v,'17-morkt-filer');click(v,'button[aria-label="Stäng"]')
    # Optional permission screen; no broad access has been given in this mock state.
    js(v,'window.mockAccess=false');textclick(v,'Mina filer','.md-home button');screenshot(v,'18-behorighet');click(v,'button[aria-label="Stäng"]');js(v,"window.mockAccess=true;window.mockMode='password'");textclick(v,'Öppna arkiv','.md-home button');textclick(v,'backup-2026-12-27.zip','.mobile-file-entry');screenshot(v,'19-losenord');textclick(v,'Avbryt','dialog[open] button');js(v,"window.mockMode='error'");textclick(v,'Skapa arkiv','.md-home button');textclick(v,'ZIP · Snabb & kompatibel','[role=radio]');click(v,'input[aria-label="Markera budget.xlsx"]');textclick(v,'Lägg till (1)');textclick(v,'Nästa');textclick(v,'Komprimera nu');wait(1900);screenshot(v,'23-felmeddelande')
    print('PASS all Android presentation screens with synthetic IPC; actual Android hardware not tested',flush=True)
finally:
    server.terminate();server.wait()
os._exit(0)
