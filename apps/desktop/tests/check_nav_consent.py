"""Renderer interaction test, synthetic Tauri bridge only (not native picker/scan)."""
import argparse, functools, http.server, pathlib, threading
from playwright.sync_api import sync_playwright
p=argparse.ArgumentParser()
p.add_argument("--chromium", default="/usr/bin/chromium")
a=p.parse_args()
root=pathlib.Path(__file__).resolve().parents[1]
class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self,*args):pass
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),functools.partial(Handler,directory=str(root/"dist")))
threading.Thread(target=server.serve_forever,daemon=True).start()
url=f"http://127.0.0.1:{server.server_port}/?lang=en"
MOCK="""
window.calls=[];let next=0;let pick=0;let tokens={};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={
metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
transformCallback:()=>++next,unregisterCallback:()=>{},
invoke:async(cmd,args={})=>{
 window.calls.push({cmd,args});
 switch(cmd){
 case 'get_system_info':return {version:'0.5.1',os:'linux',cpuCores:8,hasSevenzip:false};
 case 'browse_files':return {path:'/tmp/test-fixture',parent:'/tmp',entries:[],access:true,api:0,allFilesAccess:false};
 case 'list_file_locations':case 'list_quick_locations':return [];
 case 'take_startup_archive':return null;
 case 'begin_duplicate_selection':case 'begin_clean_disk_selection':{const token='session-'+(++next);tokens[token]=true;return token;}
 case 'clean_disk_roots':return [{label:'temp',path:'/tmp',requiresSubfolder:true}];
 case 'pick_duplicate_folder':case 'pick_clean_disk_folder':if(window.expireNext){window.expireNext=false;delete tokens[args.token];throw Error('Selection expired or denied.')}if(!tokens[args.token])throw Error('unauthorized');return '/tmp/test-fixture-'+(++pick);
 case 'clear_duplicate_selection':return;
 case 'revoke_duplicate_selection':case 'revoke_clean_disk_selection':delete tokens[args.token];return true;
 case 'scan_duplicates':if(!tokens[args.token]||'paths'in args||'path'in args)throw Error('invalid args');delete tokens[args.token];return {roots:['/tmp/test-fixture-1','/tmp/test-fixture-2'],indexed:3,bytesRead:'12',examined:3,groups:[{logicalBytesEach:'4',files:[{root:0,relativePath:'same.bin'},{root:1,relativePath:'copy.bin'}]}],comparison:[{relativePath:'missing.bin',status:'only-indexed-a'}],skipped:{protected:1,linksOrMounts:1,changedOrUnreadable:0,other:0},partial:false,cancelled:false,reason:null,deletionSupported:false};
 case 'scan_clean_disk':if(!tokens[args.token]||'paths'in args||'path'in args)throw Error('invalid args');delete tokens[args.token];return {scope:'/tmp/test-fixture-3',candidates:[{relativePath:'one.tmp',category:'temporary',ageDays:65,logicalBytes:'1024'},{relativePath:'two.temp',category:'temporary',ageDays:60,logicalBytes:'2048'}],logicalCandidateBytes:'3072',examined:5,skipped:{protected:1,recent:1,otherType:0,linksOrMounts:1,inaccessibleOrChanged:0,unknown:0},partial:false,cancelled:false,limitReason:null,deletionSupported:false};
 case 'plugin:event|listen':return ++next;
 default:return null;
 }
}};
"""
try:
 with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=a.chromium,args=["--no-sandbox"])
    page=browser.new_page(viewport={"width":1280,"height":800},locale="en-US")
    errors=[]; foreign=[]
    page.on("pageerror",lambda e: errors.append(str(e)))
    page.on("request",lambda req:foreign.append(req.url) if req.url.startswith("http") and not req.url.startswith(url.split("?")[0]) else None)
    page.add_init_script(MOCK)
    page.goto(url)
    # The existing default file browser may be open on startup.
    page.wait_for_timeout(500)
    for modal in page.locator("dialog[open]").all():
        close=modal.locator("button[aria-label='Close'], button[aria-label='Stäng']")
        if close.count():close.first.click()
    page.get_by_role("button",name="Compare",exact=True).click()
    dlg=page.locator(".duplicate-dialog")
    analyze=dlg.get_by_role("button",name="Analyze",exact=True)
    assert analyze.is_disabled()
    dlg.get_by_role("button",name="Choose folder A").click()
    dlg.get_by_text("/tmp/test-fixture-1").wait_for()
    dlg.get_by_role("button",name="Choose folder B").click()
    dlg.get_by_text("/tmp/test-fixture-2").wait_for()
    analyze.click()
    dlg.get_by_text("same.bin").wait_for()
    assert analyze.is_disabled()
    dlg.get_by_role("button",name="Folder comparison").click()
    dlg.get_by_text("Only indexed in A",exact=True).last.wait_for()
    assert dlg.get_by_role("button",name="Changes/deletion (disabled)").is_disabled()
    dlg.get_by_role("button",name="Close",exact=True).click()
    page.get_by_role("button",name="Tools",exact=True).click()
    dlg=page.locator(".clean-disk-dialog")
    analyze=dlg.get_by_role("button",name="Analyze",exact=True)
    assert analyze.is_disabled()
    dlg.get_by_role("button",name="Choose folder").click()
    dlg.get_by_text("/tmp/test-fixture-3").wait_for()
    analyze.click()
    dlg.get_by_text("one.tmp").wait_for()
    assert dlg.get_by_text("3.0 KiB",exact=True).is_visible()
    dlg.locator(".clean-disk-row input").first.uncheck()
    assert dlg.get_by_text("2.0 KiB",exact=True).is_visible()
    assert analyze.is_disabled() and dlg.get_by_role("button",name="Clean (disabled; 0 bytes freed)").is_disabled()
    dlg.get_by_role("button",name="Close",exact=True).click()
    page.get_by_role("button",name="Compare",exact=True).click()
    dlg=page.locator(".duplicate-dialog")
    dlg.get_by_role("button",name="Choose folder A").click()
    dlg.get_by_text("/tmp/test-fixture-4").wait_for()
    dlg.get_by_role("button",name="Close",exact=True).click()
    page.wait_for_timeout(200)
    page.get_by_role("button",name="Compare",exact=True).click()
    dlg=page.locator(".duplicate-dialog")
    dlg.get_by_role("button",name="Choose folder A").click()
    dlg.get_by_text("/tmp/test-fixture-5").wait_for()
    page.evaluate("window.expireNext=true")
    dlg.get_by_role("button",name="Choose folder B").click()
    dlg.get_by_text("Selection expired or was interrupted.",exact=False).wait_for()
    assert dlg.get_by_role("button",name="Analyze",exact=True).is_disabled()
    assert not dlg.get_by_text("/tmp/test-fixture-5").count()
    dlg.get_by_role("button",name="Choose folder A").click()
    dlg.get_by_text("/tmp/test-fixture-6").wait_for()
    dlg.get_by_role("button",name="Close",exact=True).click()
    page.get_by_role("button",name="Tools",exact=True).click()
    dlg=page.locator(".clean-disk-dialog")
    dlg.get_by_role("button",name="Choose folder").click()
    dlg.get_by_text("/tmp/test-fixture-7").wait_for()
    page.evaluate("window.expireNext=true")
    dlg.get_by_role("button",name="Choose folder").click()
    dlg.get_by_text("Selection expired or was interrupted.",exact=False).wait_for()
    assert dlg.get_by_role("button",name="Analyze",exact=True).is_disabled()
    dlg.get_by_role("button",name="Choose folder").click()
    dlg.get_by_text("/tmp/test-fixture-8").wait_for()
    dlg.get_by_role("button",name="Close",exact=True).click()
    page.wait_for_timeout(200)
    calls=page.evaluate("window.calls")
    scan=[c for c in calls if c["cmd"] in ["scan_duplicates","scan_clean_disk"]]
    assert len(scan)==2 and all(set(c["args"])=={"scanId","token"} for c in scan),scan
    assert any(c["cmd"]=="revoke_duplicate_selection" and c["args"]["token"] not in [s["args"]["token"] for s in scan] for c in calls)
    assert not errors and not foreign,(errors,foreign)
    browser.close()
    print("PASS synthetic renderer: both pickers, opaque token-only IPC, one-use controls, comparison, cleanup preview/exclusion, disabled deletion, close revocation; no page crashes or external requests.")
finally:server.shutdown()
