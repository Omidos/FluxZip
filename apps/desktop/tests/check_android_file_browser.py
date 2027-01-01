"""Visual and interaction regression for the compact Android file browser.
Uses a synthetic directory and a mocked IPC bridge; not a native Android test.
"""
import json, os, subprocess, sys,time
from pathlib import Path
from PySide6.QtCore import QEventLoop,QTimer,QUrl
from PySide6.QtWidgets import QApplication
from PySide6.QtWebEngineWidgets import QWebEngineView
from PySide6.QtWebEngineCore import QWebEngineScript
app=QApplication([])
root=Path(__file__).resolve().parents[1]
server=subprocess.Popen([sys.executable,"-m","http.server","4181","--bind","127.0.0.1"],cwd=root/"dist",stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
def wait(ms):
    loop=QEventLoop();QTimer.singleShot(ms,loop.quit);loop.exec()
def js(view,src):
    loop=QEventLoop();out=[]
    view.page().runJavaScript(src,lambda val:(out.append(val),loop.quit()))
    QTimer.singleShot(8000,loop.quit);loop.exec()
    return out[0] if out else None
def click(view,selector):
    assert js(view,f"!!document.querySelector({json.dumps(selector)})"),selector
    js(view,f"document.querySelector({json.dumps(selector)}).click()")
    wait(180)
def textclick(view,text,selector="button"):
    expr=f"Array.from(document.querySelectorAll({json.dumps(selector)})).find(e=>e.innerText.includes({json.dumps(text)}))"
    assert js(view,f"!!({expr})"),(text,js(view,"document.body.innerText"))
    js(view,f"({expr}).click()");wait(200)
mock=QWebEngineScript();mock.setName('Synthetic Android file browser');mock.setInjectionPoint(QWebEngineScript.DocumentCreation);mock.setWorldId(QWebEngineScript.MainWorld)
mock.setSourceCode('''
window.mockAccess=true; window.calls=[];window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
const dir="/storage/emulated/0/Download";
const names=["En mapp","archive-v0.4.0-android-arm64.apk","backup-2026-12-27-long-file-name.zip","budget.xlsx","dokument.pdf","bild.jpg","film.mp4","musik.mp3","anteckningar.md","rapport-ångström och 2026.txt",...Array.from({length:11},(_,i)=>`sample-${i+10}.txt`)];
const entries=names.map((name,i)=>({path:dir+"/"+name,name,isDir:i===0,childCount:i===0?1:null,fileCount:i?1:0,sizeBytes:i?i*1048576:0,modified:"2026-12-27T09:00:00Z"}));
window.__TAURI_INTERNALS__={transformCallback:()=>1,unregisterCallback:()=>{},invoke:async(cmd,args={})=>{calls.push({cmd,args}); switch(cmd) {
case "get_system_info":return {version:"0.4.0",cpuCores:8,hasSevenzip:false,sevenzipPath:null,os:"android"};
case "get_storage_access":return true;
case "browse_files":return {path:args.path==="/storage/emulated/0"?args.path:dir,parent:"/storage/emulated/0",entries,access:true,allFilesAccess:true,api:35};
case "inspect_inputs":return args.paths.map(path=>({path,name:path.split("/").pop(),isDir:false,fileCount:1,sizeBytes:100}));
default:return 1;}}};
''')
try:
    time.sleep(.5)
    for w,h,theme in [(360,640,'light'),(393,851,'light'),(412,915,'dark')]:
        view=QWebEngineView();view.resize(w,h);view.page().profile().setHttpUserAgent('Mozilla/5.0 (Linux; Android 15) AppleWebKit/537.36 Chrome/123.0.0.0 Mobile Safari/537.36');view.page().scripts().insert(mock);view.show();view.setUrl(QUrl(f'http://127.0.0.1:4181/?lang=sv&theme={theme}'));wait(900)
        # Native default is now the existing permission-aware Files view.
        assert js(view,"!!document.querySelector('.mobile-file-browser[open]')")
        metrics=json.loads(js(view,"""JSON.stringify((()=>{const l=document.querySelector('.mobile-files').getBoundingClientRect();const rows=[...document.querySelectorAll('.mobile-file-row')];const n=rows.find(e=>e.textContent.includes('backup-2026-12-27')).querySelector('.mobile-file-name');return {width:innerWidth,height:innerHeight,listHeight:l.height,visibleRows:rows.filter(r=>r.getBoundingClientRect().bottom<=l.bottom+1).length,nameHeight:n.getBoundingClientRect().height,lineHeight:parseFloat(getComputedStyle(n).lineHeight),horizontalOverflow:document.querySelector('.mobile-files').scrollWidth>document.querySelector('.mobile-files').clientWidth,buttonWidth:document.querySelector('.mobile-row-more').getBoundingClientRect().width}})())"""))
        # The redesign reserves the Material 64dp top bar, 48dp breadcrumb and
        # 80dp docked FAB area; it deliberately does not cover the last file.
        # Long names may occupy a true 88dp three-line row rather than clipping.
        assert metrics['listHeight']>=h-64-48-80-1,metrics
        assert metrics['visibleRows']>=int(metrics['listHeight']//88),metrics
        assert js(view,"(()=>{const list=document.querySelector('.mobile-files').getBoundingClientRect();const fab=document.querySelector('.mobile-fab').getBoundingClientRect();return list.bottom<=fab.top;})()"),metrics
        assert metrics['nameHeight']<=2*metrics['lineHeight']+1,metrics
        assert metrics['buttonWidth']>=47,metrics
        assert not metrics['horizontalOverflow'],metrics
        assert not js(view,"document.querySelector('.mobile-file-browser').innerText.includes('/storage/emulated/0')")
        if os.environ.get('FLUXZIP_SCREENSHOTS'):view.grab().save(str(Path(os.environ['FLUXZIP_SCREENSHOTS'])/f'file-browser-{w}-{theme}.png'))
        click(view,'button[aria-label="Sök"]');js(view,"(()=>{const e=document.querySelector('input[aria-label=\"Sök här\"]');const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(e,'budget');e.dispatchEvent(new Event('input',{bubbles:true}));})()");wait(180)
        assert js(view,"document.querySelectorAll('.mobile-file-row').length===1")
        click(view,'button[aria-label="Stäng sökning"]');click(view,'button[aria-label="Alternativ"]');textclick(view,'Rutnätsvy','.mobile-file-menu button');assert js(view,"!!document.querySelector('.mobile-file-grid')")
        click(view,'button[aria-label="Alternativ"]');textclick(view,'Listvy','.mobile-file-menu button')
        click(view,'button[aria-label="Alternativ"]');textclick(view,'Markera filer','.mobile-file-menu button')
        click(view,'input[aria-label="Markera budget.xlsx"]');assert js(view,"document.querySelector('.mobile-file-footer').innerText.includes('Komprimera (1)')")
        click(view,'button[aria-label="Stäng"]');view.close();view.deleteLater();wait(100)
        print('PASS compact Android (mock)',w,h,theme,metrics,flush=True)
finally:
    server.terminate();server.wait()
os._exit(0)
