"""Renderer interaction tests with a simulated Tauri host. NOT native OS tests.
Run after npm run build; requires Python playwright and a local chromium executable.
"""
import argparse, base64, functools, http.server, io, json, pathlib, threading
from playwright.sync_api import sync_playwright
from reportlab.pdfgen import canvas

p=argparse.ArgumentParser()
p.add_argument("--chromium",required=True)
p.add_argument("--screenshots",required=True)
a=p.parse_args()
root=pathlib.Path(__file__).resolve().parents[1]
output=pathlib.Path(a.screenshots);output.mkdir(parents=True,exist_ok=True)
class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self,*args): pass
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),functools.partial(Handler,directory=str(root/"dist")))
threading.Thread(target=server.serve_forever,daemon=True).start()
url=f"http://127.0.0.1:{server.server_port}/"
pdf=io.BytesIO();c=canvas.Canvas(pdf,pagesize=(360,480));c.setFont("Helvetica",22);c.drawString(35,400,"FLUXZIP PDF PREVIEW");c.rect(35,300,150,60,fill=1);c.showPage();c.save()
pdf_data=list(pdf.getvalue())
fixture=[["Bilder",0,True],["Dokument",0,True],["Musik",0,True],["Resor",0,True],["example.zip",1048576,False],["installer.apk",12163482,False],["manual.pdf",375603,False],["movie.mp4",16462643,False],["music.mp3",283443,False],["notes.txt",8192,False],["photos.jpg",5557452,False],["readme.md",454,False]]
def init(os_name,rootpath,downloads,sep):
    return """
    (()=>{const os=%s,root=%s,downloads=%s,sep=%s,samples=%s,pdf=%s;
    const calls=[];const callbacks=new Map();let id=1;window.__mockCalls=calls;const mutations=[];
    const places={home:root,downloads,desktop:root+sep+'Desktop',documents:root+sep+'Documents',music:root+sep+'Music',pictures:root+sep+'Pictures',videos:root+sep+'Videos'};
    const buildDir=raw=>{const path=places[raw]||raw||downloads;let entries=path===downloads?samples.map(([name,sizeBytes,isDir])=>({name,path:path+sep+name,sizeBytes,isDir,fileCount:isDir?0:1,modified:'2026-12-27T12:00:00Z'})):[];entries.push(...mutations.filter(x=>x.parent===path).map(x=>x.entry));return {path,parent:path===root?null:root,entries,access:true,api:os==='android'?35:0,allFilesAccess:os==='android'};};
    window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:(cb)=>{callbacks.set(id,cb);return id++;},unregisterCallback:(n)=>callbacks.delete(n),invoke:async(cmd,args={})=>{
      calls.push({cmd,args});
      if(cmd==='get_system_info')return {version:'0.5.1',os,cpuCores:8,hasSevenzip:true,sevenzipPath:null};
      if(cmd==='get_storage_access')return true;
      if(cmd==='get_android_palette')return {};
      if(cmd==='take_startup_archive')return null;
      if(cmd==='list_file_locations')return [{name:'Extern disk',path:root+sep+'External'}];
      if(cmd==='list_quick_locations')return [{id:'home',path:root,aliases:[]},{id:'downloads',path:downloads,aliases:[]},{id:'temp',path:root+sep+'Omdirigerad Åska',aliases:os==='windows'?['%%TEMP%%','%%TMP%%']:['$TMPDIR']}];
      if(cmd==='browse_files')return buildDir(args.path);
      if(cmd==='archive_vfs_index')return {format:'zip',encrypted:false,entries:[{path:'Documents',name:'Documents',parent:'',isDir:true,sizeBytes:0,encrypted:false},{path:'Documents/hello.txt',name:'hello.txt',parent:'Documents',isDir:false,sizeBytes:17,encrypted:false}]};
      if(cmd==='quick_look')return args.path.endsWith('manual.pdf')?{kind:'pdf',name:'manual.pdf',mimeType:'application/pdf',sizeBytes:pdf.length,bytes:pdf}:{kind:'text',name:'hello.txt',mimeType:'text/plain',sizeBytes:17,text:'Restored preview'};
      if(cmd==='manage_file'){if(args.action==='delete_confirmed'&&window.__mockDeleteError)throw {code:'error',message:window.__mockDeleteError};if(args.action.startsWith('create_')){const entry={name:args.name,path:args.path+sep+args.name,isDir:args.action==='create_folder',sizeBytes:0,fileCount:0};mutations.push({parent:args.path,entry});return entry.path;}return args.path;}
      if(cmd==='batch_rename_files')return args.changes.map(([p,n])=>n);
      if(cmd==='plugin:event|listen')return id++;
      if(cmd.startsWith('plugin:')||cmd==='cancel_preview'||cmd==='cancel_operation'||cmd==='clear_staged_inputs')return null;
      return null;
    }};
    window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
    })();
    """%(json.dumps(os_name),json.dumps(rootpath),json.dumps(downloads),json.dumps(sep),json.dumps(fixture),json.dumps(pdf_data))
uabase="Mozilla/5.0 %s AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36"
platforms=[
 ("linux","(X11; Linux x86_64)","/home/example","/home/example/Downloads","/","light",1280,800),
 ("windows","(Windows NT 10.0; Win64; x64)","C:\\Users\\Example","C:\\Users\\Example\\Downloads","\\","light",1280,800),
 ("macos","(Macintosh; Intel Mac OS X 10_15_7)","/Users/example","/Users/example/Downloads","/","dark",1280,800),
 ("android","(Linux; Android 15; Pixel 8)","/storage/emulated/0","/storage/emulated/0/Download","/","light",393,852),
]
with sync_playwright() as pw:
 browser=pw.chromium.launch(executable_path=a.chromium)
 for name,ua,home,downloads,sep,theme,w,h in platforms:
    page=browser.new_page(viewport={"width":w,"height":h},locale="sv-SE",user_agent=uabase%ua,color_scheme=theme)
    errors=[];foreign=[];page.on("pageerror",lambda e: errors.append(str(e)));page.on("request",lambda r:foreign.append(r.url) if r.url.startswith("http") and not r.url.startswith(url) else None)
    page.add_init_script(init(name,home,downloads,sep))
    page.goto(url);page.get_by_role("button",name="Mina filer",exact=False).first.click() if name=="android" else page.get_by_role("button",name="Filer",exact=True).first.click()
    if name=="android":
       page.locator(".mobile-file-row").first.wait_for()
       assert page.locator(".mobile-file-row").count()==12
       page.screenshot(path=str(output/"android-files.png"))
       page.get_by_role("button",name="Åtgärder för notes.txt",exact=True).click()
       page.get_by_role("button",name="Förhandsvisa",exact=True).click()
       page.get_by_text("Restored preview").wait_for()
       page.locator(".native-quick-look button[aria-label='Stäng']").click()
       page.get_by_role("button",name="Alternativ",exact=True).click()
       page.get_by_role("button",name="Ny mapp",exact=True).click()
       page.locator(".native-manage-dialog input").fill("Testmapp")
       page.locator(".native-manage-dialog").get_by_role("button",name="Ny mapp",exact=True).click()
       page.get_by_text("Testmapp",exact=True).wait_for()
       # Deletion failure is localized, no full-height dialog, no blind retry.
       page.get_by_role("button",name="Åtgärder för Testmapp",exact=True).click()
       page.get_by_role("button",name="Ta bort",exact=True).click()
       dialog=page.locator(".native-manage-dialog")
       assert dialog.bounding_box()["height"] < h*0.75
       page.screenshot(path=str(output/"android-delete.png"))
       page.evaluate("window.__mockDeleteError='Delete stopped after removing 1 selected entries; some items may remain. Permission denied'")
       dialog.get_by_role("button",name="Ta bort",exact=True).click()
       dialog.get_by_text("Borttagningen avbröts efter 1 borttagna objekt.",exact=False).wait_for()
       assert dialog.get_by_role("button",name="Ta bort",exact=True).count()==0
       assert dialog.bounding_box()["height"] < h*0.85
       dialog.get_by_role("button",name="Klar",exact=True).click()
       dialog.wait_for(state="detached")
       print(name,"PASS",errors);assert not errors and not foreign;page.close();continue
    page.locator(".native-entry").first.wait_for()
    assert page.locator(".native-entry").count()==12
    assert page.locator(".native-entry input[type=checkbox]").count()==0
    assert page.locator(".native-file-browser").evaluate("(e)=>e.scrollWidth<=e.clientWidth+1")
    if name!="linux":
        iconbox=page.locator(".native-entry .native-name .file-art").first.bounding_box()
        folderbox=page.locator(".native-entry .native-name .folder-art").first.bounding_box()
        assert abs(iconbox["x"]-folderbox["x"])<=1.5,(name,iconbox,folderbox)
    page.screenshot(path=str(output/f"desktop-{name}.png"))
    page.locator(".native-entry .native-name[title='notes.txt']").click()
    assert page.locator(".native-entry.selected").count()==1
    page.locator(".native-pane").focus()
    page.keyboard.type("notes");assert page.locator(".native-entry").count()==1
    page.keyboard.press("Escape");assert page.locator(".native-entry").count()==12
    page.get_by_role("button",name="Ny flik",exact=True).first.click();page.locator(".native-tabs [role=tab]").last.wait_for();assert page.locator(".native-tabs [role=tab]").count()==2
    page.get_by_role("button",name="Stäng flik",exact=True).last.click();page.locator(".native-tabs").wait_for(state="detached")
    # Navigate in the focused right-hand pane, not in the left pane.
    page.get_by_role("button",name="Dubbelpanel",exact=True).click();assert page.locator(".native-pane").count()==2
    page.locator(".native-pane").nth(1).focus()
    page.get_by_role("button",name="Snabbåtkomst",exact=True).click()
    page.locator(".quick-location-action").filter(has_text="Omdirigerad Åska").click()
    page.locator(".native-pane").nth(1).locator(".native-pane-path").filter(has_text="Omdirigerad Åska").wait_for()
    assert downloads in page.locator(".native-pane").nth(0).locator(".native-pane-path").inner_text()
    page.get_by_role("button",name="Snabbåtkomst",exact=True).click()
    page.keyboard.press("Escape")
    assert page.locator(".quick-access-dropdown").count()==0 and page.locator(".native-file-browser").is_visible()
    page.get_by_role("button",name="Snabbåtkomst",exact=True).click()
    page.get_by_role("button",name="Visa/dölj",exact=True).click()
    shown=page.get_by_role("checkbox",name="Visa Temp",exact=False)
    shown.uncheck();page.get_by_role("button",name="Visa/dölj",exact=True).click()
    assert page.locator(".quick-location-action").filter(has_text="Omdirigerad Åska").count()==0
    page.get_by_role("button",name="Visa/dölj",exact=True).click();shown.check()
    page.keyboard.press("Escape")
    page.get_by_role("button",name="Dubbelpanel",exact=True).click();assert page.locator(".native-pane").count()==1
    page.locator(".native-entry .native-name[title='notes.txt']").click();page.locator(".native-entry .native-name[title='readme.md']").click(modifiers=["Control"]);page.locator(".native-pane").focus();page.keyboard.press("F2");page.locator(".native-batch-rename").get_by_label("Prefix",exact=True).fill("Nytt-");page.get_by_text("Nytt-notes.txt",exact=True).wait_for();page.locator(".native-batch-rename").get_by_role("button",name="Avbryt",exact=True).click()
    page.locator(".native-entry .native-name[title='example.zip']").dblclick()
    page.locator(".native-archive-rows").get_by_text("Documents").dblclick()
    archive_member=page.locator(".native-archive-row").filter(has_text="hello.txt")
    archive_member.click();assert archive_member.evaluate("(e)=>document.activeElement===e")
    page.keyboard.press("Enter")
    page.get_by_text("Restored preview").wait_for()
    page.locator(".native-quick-look button[aria-label='Stäng']").click()
    archive_member.click();page.keyboard.press("Space")
    page.get_by_text("Restored preview").wait_for()
    page.locator(".native-quick-look button[aria-label='Stäng']").click()
    archive_member.click()
    page.locator(".native-archive-browser .native-footer").get_by_role("button",name="Förhandsvisa",exact=True).click()
    page.get_by_text("Restored preview").wait_for()
    if name=="linux":page.screenshot(path=str(output/"archive-preview.png"))
    page.locator(".native-quick-look button[aria-label='Stäng']").click();page.locator(".native-archive-browser button[aria-label='Stäng']").click()
    menu_entry=page.locator(".native-entry .file-entry").filter(has=page.locator(".native-name[title='manual.pdf']"))
    menu_entry.click(button="right")
    page.locator(".native-context").wait_for()
    # A secondary click after contextmenu must not dismiss or activate a file.
    menu_entry.dispatch_event("click",{"button":2,"bubbles":True})
    assert page.locator(".native-context").is_visible()
    page.locator(".native-context").get_by_role("menuitem",name="Stäng",exact=True).click()
    menu_entry.focus();page.keyboard.press("Shift+F10")
    page.locator(".native-context").wait_for()
    menu=page.locator(".native-context")
    assert menu.get_by_role("menuitem").first.evaluate("(e)=>e===document.activeElement")
    page.keyboard.press("ArrowDown")
    assert menu.get_by_role("menuitem").nth(1).evaluate("(e)=>e===document.activeElement")
    page.keyboard.press("Escape")
    assert menu.count()==0 and menu_entry.evaluate("(e)=>e===document.activeElement")
    menu_entry.click()
    page.get_by_role("button",name="Åtgärder för markerade filer",exact=True).click()
    page.locator(".native-context").wait_for()
    page.locator(".native-context").get_by_role("menuitem",name="Förhandsvisa",exact=True).click()
    page.locator(".pdf-canvas-wrap canvas").wait_for()
    page.wait_for_function("document.querySelector('.pdf-canvas-wrap canvas')?.width>680",timeout=20000)
    page.wait_for_function("""()=>{const c=document.querySelector('.pdf-canvas-wrap canvas');if(!c)return false;const d=c.getContext('2d').getImageData(0,0,c.width,c.height).data;let count=0;for(let i=0;i<d.length;i+=40)if(d[i+3]&&d[i]<80&&d[i+1]<80&&d[i+2]<80)count++;return count>100;}""",timeout=20000)
    if name=="linux":page.screenshot(path=str(output/"pdf-preview.png"))
    page.locator(".native-quick-look button[aria-label='Stäng']").click()
    page.get_by_role("button",name="Ny mapp",exact=True).click()
    field=page.locator(".native-manage-dialog input")
    field.fill("test")
    assert field.evaluate("""(e)=>{e.focus();e.select();return document.execCommand('insertText',false,'Övning År')}""")
    assert field.input_value()=="Övning År"
    page.locator(".native-manage-dialog").get_by_role("button",name="Ny mapp",exact=True).click()
    page.locator(".native-name[title='Övning År']").wait_for()
    print(name,"PASS",errors);assert not errors and not foreign;page.close()
 browser.close()
server.shutdown()
