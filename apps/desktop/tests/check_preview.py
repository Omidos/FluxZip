"""Optional actual Qt WebEngine rendering test of the browser preview (no native bridge).
Requires PySide6 Addons. Run after npm run build from apps/desktop.
"""
import json, os, subprocess, sys, time
from pathlib import Path
from PySide6.QtCore import QEventLoop,QTimer,QUrl
from PySide6.QtWidgets import QApplication
from PySide6.QtWebEngineWidgets import QWebEngineView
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
    assert js(view,f"!!({expr})"),text
    js(view,f"({expr}).click()")
    wait(120)
def assert_visible(view,text):
    got=js(view,f"(()=>{{let e=[...document.querySelectorAll('button')].find(e=>e.innerText.includes({json.dumps(text)})); if(!e)return null;let r=e.getBoundingClientRect();return JSON.stringify([r.top,r.bottom,innerHeight,e.disabled]);}})()")
    assert got,(text,got)
    top,bottom,height,disabled=json.loads(got);assert (top>=0 and bottom<=height+1 and not disabled),(text,got)
try:
    time.sleep(.5)
    for width,height,platform in [(1280,800,"Linux x86_64"),(1280,800,"Windows NT 10.0; Win64; x64"),(1280,800,"Macintosh; Intel Mac OS X 14_0"),(800,640,"Linux x86_64"),(390,844,"Linux x86_64"),(360,640,"Linux x86_64")]:
        view=QWebEngineView();view.resize(width,height);view.page().profile().setHttpUserAgent(f"Mozilla/5.0 ({platform}) AppleWebKit/537.36 Chrome/123.0.0.0 Safari/537.36");view.show()
        view.setUrl(QUrl("http://127.0.0.1:4179/?lang=sv&theme=light"));wait(1200)
        assert js(view,"document.querySelector('.app-shell')!==null")
        click(view,"Skapa arkiv");assert_visible(view,"Komprimera nu")
        assert js(view,"!!document.querySelector('.desktop-quick-compress')")
        assert js(view,"!!document.querySelector('.windows')" if "Windows" in platform else "!!document.querySelector('.macos')" if "Macintosh" in platform else "!!document.querySelector('.cutefish')")
        # Default name can be submitted without a save picker. Format and settings remain on one page.
        click(view,"Bläddra");click(view,"Avancerade inställningar")
        assert_visible(view,"Komprimera nu")
        if os.environ.get("FLUXZIP_SCREENSHOTS"):view.grab().save(f"/tmp/flux-wizard-{platform.split()[0]}-{width}.png")
        click(view,"Komprimera nu");wait(4000)
        assert js(view,"document.body.textContent.includes('Sparat utrymme i arkivet')"),js(view,"document.body.innerText")
        click(view,"Visa arkiv");click(view,"Packa upp allt")
        click(view,"Packa upp","dialog[open] .btn.primary");wait(4000)
        assert js(view,"document.body.textContent.includes('Klart!')")
        click(view,"Tillbaka till start");click(view,"Filer",".top-nav button")
        assert js(view,"!!document.querySelector('input[aria-label=\"Markera backup_2026.zip\"]')")
        js(view,"document.querySelector('input[aria-label=\"Markera backup_2026.zip\"]').click()");wait(120)
        click(view,"Rutnät")
        assert js(view,"document.querySelector('input[aria-label=\"Markera backup_2026.zip\"]').checked")
        if width>640:
            click(view,"Dubbelpanel")
            assert js(view,"document.querySelectorAll('.browser-pane').length===2")
        if os.environ.get("FLUXZIP_SCREENSHOTS"):view.grab().save(f"/tmp/flux-files-{platform.split()[0]}-{width}.png")
        print("PASS browser preview",platform,width,height,flush=True)
        view.close();view.deleteLater();wait(100)
finally:
    server.terminate()
    server.wait()
os._exit(0)
