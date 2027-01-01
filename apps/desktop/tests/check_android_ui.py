"""Android screen/IPC contract smoke test with a mock Tauri bridge.
This does not test the Android APK, permission APIs or actual archive engine.
Requires PySide6 Addons. Run after npm run build from apps/desktop.
"""
import json, os, subprocess, sys,time
from pathlib import Path
from PySide6.QtCore import QEventLoop,QTimer,QUrl
from PySide6.QtWidgets import QApplication
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWebEngineCore import QWebEngineScript
app=QApplication([])
root=Path(__file__).resolve().parents[1]
server=subprocess.Popen([sys.executable,"-m","http.server","4179","--bind","127.0.0.1"],cwd=root/"dist",stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
def wait(ms):
    loop=QEventLoop();QTimer.singleShot(ms,loop.quit);loop.exec()
def js(view,src):
    loop=QEventLoop();out=[]
    view.page().runJavaScript(src,lambda val:(out.append(val),loop.quit()))
    QTimer.singleShot(8000,loop.quit);loop.exec()
    return out[0] if out else None
def click(view,text,selector="button"):
    expr=f"Array.from(document.querySelectorAll({json.dumps(selector)})).find(e=>e.innerText.includes({json.dumps(text)}))"
    assert js(view,f"!!({expr})"),(text,js(view,"document.body.innerText"))
    js(view,f"({expr}).click()")
    wait(250)
mock=QWebEngineScript()
mock.setName("Mocked bridge")
mock.setInjectionPoint(QWebEngineScript.DocumentCreation)
mock.setWorldId(QWebEngineScript.MainWorld)
mock.setSourceCode("""
window.mockAccess=false;
window.calls=[];
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
let id=0;
window.__TAURI_INTERNALS__={
  transformCallback:()=>++id,unregisterCallback:()=>{},
  invoke:async(cmd,args={})=>{
    window.calls.push({cmd,args});
    switch(cmd){
      case "get_system_info":return {version:"0.4.1",cpuCores:8,hasSevenzip:false,sevenzipPath:null,os:"android"};
      case "get_storage_access":return window.mockAccess;
      case "request_storage_access":window.mockAccess=true;return;
      case "browse_files":return {path:window.mockAccess?"/storage/emulated/0/Download":"",parent:window.mockAccess?"/storage/emulated/0":null,access:window.mockAccess,allFilesAccess:window.mockAccess,api:35,entries:window.mockAccess?[{path:"/storage/emulated/0/Download/Fil å.txt",name:"Fil å.txt",isDir:false,fileCount:1,sizeBytes:100,modified:"2026-12-27T09:00:00Z"}]:[]};
      case "inspect_inputs":return args.paths.map(path=>({path,name:path.split("/").pop(),isDir:true,fileCount:1,sizeBytes:100}));
      case "pick_documents":return args.kind==="destination"?["tree/mock"]:["/safe/staged.txt"];
      case "list_archive":return {path:args.path,format:"zip",engine:"fluxzip-zip",encrypted:false,total_uncompressed:100,total_compressed:80,entries:[{path:"Fil å.txt",is_dir:false,uncompressed_size:100,compressed_size:80,modified:null,crc32:null,encrypted:false,method:"Deflate",has_block_index:false}]};
      case "check_compress_destination":return {exists:false,suggestedOutput:args.output,canReplace:false,checkable:true};
      case "start_compress":return {engine:"fluxzip-zip",format:"zip",input_bytes:100,output_bytes:80,files_count:1,directories_count:1,elapsed_ms:100,speed_bytes_per_sec:1000,ratio_percent:80,output_paths:["/storage/emulated/0/Download/Download.zip"]};
      case "start_extract":return {engine:"fluxzip-zip",format:"zip",input_bytes:80,output_bytes:100,files_count:1,directories_count:1,elapsed_ms:100,speed_bytes_per_sec:1000,ratio_percent:80,output_paths:["tree/mock"]};
      default:return 1;
    }
  }
};
""")
try:
    time.sleep(.5)
    view=QWebEngineView();view.resize(360,640)
    view.page().profile().setHttpUserAgent("Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Chrome/123.0.0.0 Mobile Safari/537.36")
    view.page().scripts().insert(mock);view.show();view.setUrl(QUrl("http://127.0.0.1:4179/?lang=sv&theme=dark"));wait(1200)
    assert js(view,"document.querySelector('.android')!==null")
    assert js(view,"!!document.querySelector('.mobile-file-browser[open]')")
    assert not js(view,"calls.some(x=>x.cmd==='request_storage_access')"), "No automatic permission prompt on startup"
    assert js(view,"!!document.querySelector('.mobile-file-browser button[aria-label=\"Stäng\"]')")
    js(view,"document.querySelector('.mobile-file-browser button[aria-label=\"Stäng\"]').click()");wait(250)
    click(view,"Skapa arkiv")
    assert js(view,"document.body.textContent.includes('Tillåt åtkomst till alla filer')")
    click(view,"Öppna behörighetsinställning")
    js(view,"window.dispatchEvent(new Event('focus'))");wait(350)
    assert js(view,"document.body.textContent.includes('Fil å.txt')")
    click(view,"Välj den här mappen")
    click(view,"Avancerade inställningar")
    assert js(view,"(()=>{const e=[...document.querySelectorAll('button')].find(x=>x.innerText.includes('Komprimera nu'));const r=e.getBoundingClientRect();return r.top>=0&&r.bottom<=innerHeight+1&&!e.disabled})()")
    click(view,"Komprimera nu");wait(500)
    req=json.loads(js(view,"JSON.stringify(calls.find(x=>x.cmd==='start_compress').args.request)"))
    assert req["inputs"]==["/storage/emulated/0/Download"] and req["destination"]=="downloads",req
    click(view,"Visa arkiv")
    click(view,"Packa upp allt")
    click(view,"Välj destinationsmapp")
    click(view,"Packa upp","dialog[open] .btn.primary")
    wait(500)
    req=json.loads(js(view,"JSON.stringify(calls.find(x=>x.cmd==='start_extract').args.request)"))
    assert req["outputDir"]=="tree/mock",req
    assert js(view,"document.body.textContent.includes('Klart!')")
    print("PASS mock Android UI: permission action, resume refresh, whole Download selection, compress/extract destination IPC, fixed footer.",flush=True)
finally:
    server.terminate();server.wait()
os._exit(0)
