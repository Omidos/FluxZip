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
const names=["Dokument 2026","FluxZip-0.4.0-android-arm64.apk","backup-2026-12-27.zip","Download.zip","budget.xlsx","dokument.pdf","bild.jpg","film.mp4","musik.mp3","anteckningar.md","rapport-ångström och 2026.txt",...Array.from({length:11},(_,i)=>`sample-${i+10}.txt`)];
const entries=names.map((name,i)=>({path:dir+"/"+name,name,isDir:i===0,childCount:i===0?8:null,fileCount:i?1:0,sizeBytes:i?i*1048576:0,modified:"2026-12-27T09:00:00Z"}));
const archiveEntries=[{path:"Dokument 2026/",is_dir:true,uncompressed_size:0,compressed_size:0,modified:null,crc32:null,encrypted:false,method:"Store",has_block_index:false},{path:"Dokument 2026/Årsrapport 2026.pdf",is_dir:false,uncompressed_size:8672200,compressed_size:3121024,modified:"2026-12-27T09:00:00Z",crc32:1,encrypted:false,method:"Deflate",has_block_index:true},{path:"budget.xlsx",is_dir:false,uncompressed_size:1472420,compressed_size:865222,modified:null,crc32:1,encrypted:false,method:"Deflate",has_block_index:false},{path:"bild.jpg",is_dir:false,uncompressed_size:832119,compressed_size:74200,modified:null,crc32:1,encrypted:false,method:"Deflate",has_block_index:false}];
let id=0;const callbacks={},eventHandlers={};window.__TAURI_INTERNALS__={transformCallback:(cb)=>{callbacks[++id]=cb;return id;},unregisterCallback:()=>{},invoke:async(cmd,args={})=>{calls.push({cmd,args}); switch(cmd) {
case "plugin:event|listen":eventHandlers[args.event]=callbacks[args.handler];return args.handler;
case "plugin:event|unlisten":delete eventHandlers[args.event];return;
case "get_system_info":return {version:"0.4.1",cpuCores:8,hasSevenzip:false,sevenzipPath:null,os:"android"};
case "get_android_palette":return {light:{primary:"#6750a4", "on-primary":"#ffffff", container:"#eaddff", "on-container":"#21005d",surface:"#fffbfe", "surface-low":"#f7f2fa", "surface-high":"#ece6f0", "on-surface":"#1d1b20", "on-variant":"#49454f"},dark:{primary:"#d0bcff", "on-primary":"#381e72",container:"#4f378b", "on-container":"#eaddff",surface:"#141218", "surface-low":"#1d1b20", "surface-high":"#2b2930", "on-surface":"#e6e1e5", "on-variant":"#cac4d0"}};
case "get_storage_access":return window.mockAccess;
case "request_storage_access":window.mockAccess=true;return;
case "browse_files":return {path:window.mockAccess?dir:"",parent:window.mockAccess?"/storage/emulated/0":null,entries:window.mockAccess?entries:[],access:window.mockAccess,allFilesAccess:window.mockAccess,api:35};
case "inspect_inputs":return args.paths.map(path=>{const e=entries.find(x=>x.path===path);return e?{...e,sizeBytes:e.isDir?12872000:e.sizeBytes,fileCount:e.isDir?8:1}:{path,name:path.split("/").pop(),isDir:true,fileCount:3,sizeBytes:12872000}});
case "pick_documents":return args.kind==="destination"?["tree/mock/Projekt"]:[dir+"/backup-2026-12-27.zip"];
case "list_archive":if(window.mockMode==='password'&&!args.password)throw {code:'password_required',message:'Password required'};return {path:args.path,format:"zip",engine:"fluxzip-zip",encrypted:window.mockMode==='password',total_uncompressed:10976739,total_compressed:4060446,entries:archiveEntries};
case "check_compress_destination":{const exists=entries.some(e=>e.name===args.output)&&window.mockMode!=="race";return {exists,suggestedOutput:exists?args.output.replace(/\\.(zip|7z|tar\\.zst)$/i," (1).$1"):args.output,canReplace:exists,checkable:true};}
case "rename_archive":{if(entries.some(e=>e.name===args.newName))throw {code:"already_exists",message:"Destination already exists"};const ent=entries.find(e=>e.path===args.path);if(!ent)throw {code:"error",message:"missing"};ent.name=args.newName;ent.path=dir+"/"+args.newName;return ent.path;}
case "delete_archive":{const i=entries.findIndex(e=>e.path===args.path);if(i<0)throw {code:"error",message:"Missing"};entries.splice(i,1);return;}
case "start_compress":if(window.mockMode==="race"){window.mockMode="normal";throw {code:"already_exists",message:"Destination already exists"}};eventHandlers['fluxzip:progress']?.({event:'fluxzip:progress',payload:{phase:'compress',bytes_processed:8238080,total_bytes:12872000,compressed_bytes:3080000,files_processed:5,total_files:9,current_entry:'Dokument 2026/Årsrapport 2026.pdf',speed_bytes_per_sec:32700000,eta_seconds:0.4,percent:64,engine:'fluxzip-zip',blocks_completed:41,blocks_total:64}});await new Promise(r=>setTimeout(r,650));if(window.mockMode==='error')throw {code:'io_error',message:'Destinationen är skrivskyddad. Välj en annan mapp.'};return {engine:"fluxzip-zip",format:"zip",input_bytes:12872000,output_bytes:4807600,files_count:9,directories_count:1,elapsed_ms:380,speed_bytes_per_sec:33873684,ratio_percent:37.35,output_paths:[dir+"/"+(args.request.keepBoth?args.request.output.replace(/\\.(zip|7z|tar\\.zst)$/i," (1).$1"):args.request.output)]};
case "start_extract":await new Promise(r=>setTimeout(r,900));return {engine:"fluxzip-zip",format:"zip",input_bytes:4807600,output_bytes:12872000,files_count:9,directories_count:1,elapsed_ms:280,speed_bytes_per_sec:45971428,ratio_percent:37.35,output_paths:[dir+"/backup-2026-12-27"]};
case "test_archive":return {engine:"fluxzip-zip",format:"zip",input_bytes:4807600,output_bytes:12872000,files_count:9,directories_count:1,elapsed_ms:110,speed_bytes_per_sec:117018181,ratio_percent:37.35,output_paths:[]};
default:return 1;}}};
''')
def make(theme='light'):
    view=QWebEngineView();view.resize(*map(int,os.getenv('FLUX_VIEWPORT','393x851').split('x')));view.page().profile().setHttpUserAgent('Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Chrome/123.0.0.0 Mobile Safari/537.36');view.page().scripts().insert(mock);view.show();view.setUrl(QUrl(f'http://127.0.0.1:{port}/?lang=sv&theme={theme}'));wait(900);return view
def divider(view,selector,minimum=1):
    measured=js(view,"JSON.stringify(Array.from(document.querySelectorAll("+json.dumps(selector)+")).filter(e=>e.getClientRects().length).map(e=>{const s=getComputedStyle(e,'::after');return [s.content,s.height,s.backgroundColor,s.pointerEvents]}))")
    rows=json.loads(measured)
    assert len(rows)>=minimum and all(r[0]=='""' and r[1]=='1px' and r[2] not in ('transparent','rgba(0, 0, 0, 0)') and r[3]=='none' for r in rows), (selector,rows)
def setvalue(view,selector,value):
    js(view,f"(()=>{{const e=document.querySelector({json.dumps(selector)}),s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;s.call(e,{json.dumps(value)});e.dispatchEvent(new Event('input',{{bubbles:true}}));}})()");wait(150)
def last_req(view,command='start_compress'):
    return json.loads(js(view,f"JSON.stringify(calls.filter(x=>x.cmd==={json.dumps(command)}).at(-1).args.request)"))
def count_compress(view):return js(view,"calls.filter(x=>x.cmd==='start_compress').length")
def start_folder(view):
    textclick(view,'Skapa arkiv','.md-home button');textclick(view,'Välj den här mappen');assert js(view,"document.querySelector('#output-path').value==='Download.zip'")
def finish(view):textclick(view,'Klar','.md-operation-actions button');wait(180)
def go_done(view):wait(900);assert js(view,"document.body.textContent.includes('Klart!')"),js(view,"document.body.innerText")
try:
    time.sleep(.4);v=make();screenshot(v,'01-start');divider(v,'.md-home-row:not(:last-child)',2)
    # Three action taps for the whole Download folder, down from the format/files wizard.
    textclick(v,'Skapa arkiv','.md-home button');screenshot(v,'02-valj-filer')
    textclick(v,'Välj den här mappen');screenshot(v,'03-komprimera-en-vy')
    assert js(v,"document.querySelector('#output-path').value==='Download.zip'")
    click(v,'section.md-quick-compress header button[aria-label="Tillbaka"]');screenshot(v,'04-tillbaka-urval-kvar')
    textclick(v,'Fortsätt (1)');assert js(v,"document.querySelector('#output-path').value==='Download.zip'")
    textclick(v,'Avancerade inställningar');screenshot(v,'05-avancerat');textclick(v,'Avancerade inställningar')
    before=count_compress(v);textclick(v,'Komprimera nu');assert count_compress(v)==before;screenshot(v,'06-namnekrock')
    textclick(v,'Avbryt','.flux-conflict button');assert js(v,"document.querySelector('#output-path').value==='Download.zip'")
    textclick(v,'Komprimera nu');textclick(v,'Behåll båda','.flux-conflict button');screenshot(v,'07-forlopp');go_done(v);assert last_req(v)['keepBoth'] is True and last_req(v)['overwrite']=='error';screenshot(v,'08-resultat-utan-manuell-jamforelse');assert not js(v,"document.querySelector('.md-operation-content').innerText.includes('Jämför tiden')");finish(v)
    # Rename directly in collision prompt, with no overwrite.
    start_folder(v);textclick(v,'Komprimera nu');setvalue(v,'#conflict-name','Ny backup.zip');screenshot(v,'09-nytt-arkivnamn');textclick(v,'Byt namn','.flux-conflict button');go_done(v);assert last_req(v)['output']=='Ny backup.zip' and last_req(v)['overwrite']=='error';finish(v)
    # Confirm replacement separately; cancellation leaves source selection unchanged.
    start_folder(v);textclick(v,'Komprimera nu');before=count_compress(v);textclick(v,'Ersätt…','.flux-conflict button');screenshot(v,'10-bekrafta-ersatt');assert count_compress(v)==before;textclick(v,'Ersätt arkiv','.flux-conflict button');go_done(v);assert last_req(v)['overwrite']=='overwrite' and not last_req(v)['keepBoth'];finish(v)
    # Recover from arbitrary engine error without clearing the name/format/draft.
    start_folder(v);setvalue(v,'#output-path','Mitt arkiv.zip');js(v,"window.mockMode='error'");textclick(v,'Komprimera nu');wait(900);screenshot(v,'11-felmeddelande');textclick(v,'Ändra och försök igen','.md-operation-actions button');assert js(v,"document.querySelector('#output-path').value==='Mitt arkiv.zip'");screenshot(v,'12-fel-tillbaka-med-draft');js(v,"window.mockMode='normal'");textclick(v,'Komprimera nu');go_done(v);finish(v)
    # An existing ZIP can be renamed and deleted from one context menu.
    textclick(v,'Mina filer','.md-home button');screenshot(v,'13-filhanterare');click(v,'button[aria-label="Åtgärder för backup-2026-12-27.zip"]');screenshot(v,'14-arkivatgarder');divider(v,'.mobile-archive-sheet button.md-setting-row:not(:last-child):not(:has(+.danger))',4);textclick(v,'Byt namn','.mobile-archive-sheet button');screenshot(v,'15-byt-namn');setvalue(v,'#archive-new-name','Omdöpt backup.zip');textclick(v,'Spara','.flux-conflict button');wait(400);assert js(v,"!!document.querySelector('button[aria-label=\"Åtgärder för Omdöpt backup.zip\"]')")
    click(v,'button[aria-label="Åtgärder för Omdöpt backup.zip"]');textclick(v,'Ta bort','.mobile-archive-sheet button');screenshot(v,'16-ta-bort-bekraftelse');textclick(v,'Ta bort','.flux-conflict button');wait(450);assert not js(v,"!!document.querySelector('button[aria-label=\"Åtgärder för Omdöpt backup.zip\"]')")
    # Quick extract opens destination immediately without going through the archive listing.
    click(v,'button[aria-label="Åtgärder för Download.zip"]');textclick(v,'Packa upp','.mobile-archive-sheet button');screenshot(v,'17-snabb-uppackning');divider(v,'.md-archive-row:not(.selected):not(:last-child)',2);textclick(v,'Packa upp','dialog[open] .btn.primary');wait(1300);screenshot(v,'18-uppackning-klar');finish(v)
    # Independent reference, no data entry required.
    click(v,'button[aria-label="Inställningar"]');divider(v,'.md-radio-row:has(+ :is(.md-radio-row,.md-switch-row))',3);screenshot(v,'19a-installningar');textclick(v,'Uppmätta referenstester','summary');js(v,"document.querySelector('.md-settings-body').scrollTop=2000");screenshot(v,'19-referens-under-installningar');assert not js(v,"!!document.querySelector('.reference-benchmarks select')||!!document.querySelector('.reference-benchmarks input')")
    js(v,"document.querySelector('.md-settings-body').scrollTop=0");textclick(v,'Mörkt','label.md-radio-row');click(v,'dialog[open] button[aria-label="Tillbaka"]');screenshot(v,'20-mork-start');divider(v,'.md-home-row:not(:last-child)',2);textclick(v,'Skapa arkiv','.md-home button');screenshot(v,'21-mork-filval');textclick(v,'Välj den här mappen');screenshot(v,'22-mork-komprimering');
    print('PASS 0.4.1 mock Android workflow: retained selection and name, three collision policies, actual failure recovery, rename/delete, quick extraction, references separate; physical Android not tested',flush=True)
finally:
    server.terminate();server.wait()
os._exit(0)
