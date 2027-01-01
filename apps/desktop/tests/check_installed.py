"""Installed Linux UI regression test using native Tauri WebDriver, not a mock.
Run inside X11 or Wayland with tauri-driver and WebKitWebDriver installed.
"""
import argparse, hashlib, json, os, pathlib, subprocess, tempfile, time, urllib.request, urllib.error, sys, zipfile

p=argparse.ArgumentParser(); p.add_argument('application'); p.add_argument('--port',type=int,default=4444); p.add_argument('--open-with',action='store_true'); a=p.parse_args()
root=f'http://127.0.0.1:{a.port}'
def call(method,path,body=None):
    data=None if body is None else json.dumps(body).encode()
    req=urllib.request.Request(root+path,data=data,method=method,headers={'Content-Type':'application/json'})
    with urllib.request.urlopen(req,timeout=60) as r: return json.load(r)['value']
def eventually(fn, seconds=60):
    end=time.monotonic()+seconds
    while time.monotonic()<end:
        try:
            if value:=fn(): return value
        except Exception: pass
        time.sleep(.25)
    raise AssertionError(f'UI condition timed out: {fn}')
driver=subprocess.Popen(['tauri-driver','--port',str(a.port)])
session=None
startup_fixture=tempfile.TemporaryDirectory(prefix='fluxzip-launch-') if a.open_with else None
options={'application':str(pathlib.Path(a.application).resolve())}
if startup_fixture:
    archive=pathlib.Path(startup_fixture.name)/'Öppna med FluxZip.zip'
    with zipfile.ZipFile(archive,'w') as z: z.writestr('unique-open-with-member.txt','startup fixture')
    options['args']=[str(archive)]
try:
    eventually(lambda:call('GET','/status').get('ready'),20)
    session=call('POST','/session',{'capabilities':{'alwaysMatch':{'tauri:options':options}}})['sessionId']
    prefix=f'/session/{session}'
    def js(script,*args): return call('POST',prefix+'/execute/sync',{'script':script,'args':list(args)})
    def elem(selector): return call('POST',prefix+'/element',{'using':'css selector','value':selector})['element-6066-11e4-a52e-4f735466cecf']
    def text_button(label,selector='button'):
        # The WebDriver clicks the actual rendered control, not the backend API.
        idx=eventually(lambda:js('return [...document.querySelectorAll(arguments[0])].findIndex(x=>x.innerText.trim()===arguments[1]&&!x.disabled&&x.getClientRects().length)>-1? [...document.querySelectorAll(arguments[0])].findIndex(x=>x.innerText.trim()===arguments[1]&&!x.disabled&&x.getClientRects().length)+1:0',selector,label))
        ids=call('POST',prefix+'/elements',{'using':'css selector','value':selector}); e=ids[idx-1]['element-6066-11e4-a52e-4f735466cecf'];call('POST',prefix+'/element/'+e+'/click',{})
    def enter(selector,value):
        e=eventually(lambda:elem(selector));call('POST',prefix+'/element/'+e+'/clear',{});call('POST',prefix+'/element/'+e+'/value',{'text':value,'value':list(value)})
        current=js('return document.querySelector(arguments[0])?.value',selector)
        if current!=value:
            # GTK WebDriver key translation may drop Unicode or uppercase
            # characters when switching between nested native dialogs. Do not
            # submit a corrupted name. Exercise the focused editable field
            # through the browser's real editing command (paste-like input),
            # which fires the normal input/React path, not a backend invocation.
            print('WebDriver typed a different value:',repr(current),'expected:',repr(value),flush=True)
            result=js('const e=document.querySelector(arguments[0]);e.focus();e.select();return document.execCommand("insertText",false,arguments[1]);',selector,value)
            assert result, 'WebKit editable-field insertion failed'
        eventually(lambda:js('return document.querySelector(arguments[0])?.value',selector)==value)

    def click(selector):
        e=eventually(lambda:elem(selector));call('POST',prefix+'/element/'+e+'/click',{})
    def visible(selector):
        return js('return [...document.querySelectorAll(arguments[0])].some(x=>x.getClientRects().length)',selector)
    def enter_path(path):
        # Native desktop breadcrumbs toggle an address input, with Enter committing the path.
        if visible('button[aria-label="Redigera sökväg"]'):
            if not visible('.native-address input[aria-label="Sökväg"]'):
                click('button[aria-label="Redigera sökväg"]')
            selector='.native-address input[aria-label="Sökväg"]'
            enter(selector,str(path))
            e=elem(selector);call('POST',prefix+'/element/'+e+'/value',{'text':'','value':['']})
            eventually(lambda:not visible(selector))
        else:
            enter('input[aria-label="Sökväg"]',str(path));text_button('Gå')
    def entry(name):
        return eventually(lambda:elem('.native-entry .native-name[title='+json.dumps(name,ensure_ascii=False)+']'))
    def menu_for(name):
        # Real WebDriver right-button click on the visible entry opens the file manager menu.
        element=entry(name)
        # Capture actual events: some WebKitWebDriver/GTK combinations synthesize
        # primary clicks instead of the requested secondary-button action.
        js("""if(!window.__fluxMenuTraceInstalled){window.__fluxMenuTraceInstalled=true;
        for(const t of ['pointerdown','pointerup','mousedown','mouseup','click','auxclick','contextmenu'])
          document.addEventListener(t,e=>window.__fluxMenuTrace?.push([t,e.button,e.buttons,e.target.closest?.('.native-entry')?.querySelector('.native-name')?.title??null]),true);}
        window.__fluxMenuTrace=[];""")
        call('POST',prefix+'/actions',{'actions':[{'type':'pointer','id':'menu-mouse','parameters':{'pointerType':'mouse'},'actions':[
            {'type':'pointerMove','duration':0,'x':0,'y':0,'origin':{'element-6066-11e4-a52e-4f735466cecf':element}},
            {'type':'pointerDown','button':2},{'type':'pause','duration':150},{'type':'pointerUp','button':2}
        ]}]})
        call('DELETE',prefix+'/actions')
        time.sleep(.25)
        trace=js('return window.__fluxMenuTrace')
        if not visible('.native-context button'):
            print('Native secondary-button event trace:',json.dumps(trace,ensure_ascii=False),flush=True)
            # If WebKit delivered a real secondary/context event to this entry,
            # missing-menu behavior is an application regression: fail the gate.
            assert not any(e[3]==name and (e[0]=='contextmenu' or e[1]==2) for e in trace), 'Secondary event delivered, but file menu did not open'
            # The input driver did not deliver the requested secondary action.
            # Exercise the exact same visible menu through the accessible
            # primary-action button; no backend calls, mocks or skipped operations.
            print('WebKit input driver did not deliver secondary event; testing visible Actions button',flush=True)
            call('POST',prefix+'/element/'+element+'/click',{})
            click('button[aria-label="Åtgärder för markerade filer"]')
        eventually(lambda:visible('.native-context button'))
    def add_selected(n=2):
        eventually(lambda:js('return document.querySelectorAll(".file-item input:checked").length')==n)
        # 0.5 footer says Lägg till; old 0.4.1 includes selected item count.
        button_contains('Lägg till','.native-footer button' if visible('.native-footer') else '.file-footer button')
    def native_manage(label, name=None):
        selector='dialog.native-manage-dialog[open]'
        eventually(lambda:visible(selector))
        if name is not None: enter(selector+' input',name)
        text_button(label,selector+' button')

    def wait_text(s): return eventually(lambda:js('return document.body.innerText.includes(arguments[0])',s))
    def button_contains(label, selector='button'):
        idx=eventually(lambda:js('let i=[...document.querySelectorAll(arguments[0])].findIndex(x=>x.innerText.includes(arguments[1])&&!x.disabled&&x.getClientRects().length);return i+1',selector,label))
        e=call('POST',prefix+'/elements',{'using':'css selector','value':selector})[idx-1]['element-6066-11e4-a52e-4f735466cecf'];call('POST',prefix+'/element/'+e+'/click',{})
    if startup_fixture:
        wait_text('unique-open-with-member.txt')
        assert not visible('dialog.native-file-browser[open]'), 'OS archive association must override file-manager startup'
        print('PASS installed archive startup with Unicode and spaces')
        sys.exit(0)
    with tempfile.TemporaryDirectory(prefix='fluxzip-gui-') as tmp:
        base=pathlib.Path(tmp); source=base/'källor'; source.mkdir(); (source/'Mapp med mellanrum').mkdir(); (source/'Mapp med mellanrum'/'Tom').mkdir()
        fixture={'År 2027.txt':b'hello'*1000,'Mapp med mellanrum/ö.txt':b'\x00\x01'*10000}
        for name,data in fixture.items(): (source/name).write_bytes(data)
        # Force Swedish through the visible setting if the UI follows the runner's locale.
        wait_text('FluxFiles')
        eventually(lambda:visible('dialog.native-file-browser[open]'))
        click('dialog.native-file-browser[open] button[aria-label=\"Stäng\"], dialog.native-file-browser[open] button[aria-label=\"Close\"]')
        eventually(lambda:not visible('dialog.native-file-browser[open]'))
        if not js('return document.body.innerText.includes("Skapa arkiv")'):
            click('button[aria-label="Byt till svenska"]')
        text_button('Skapa arkiv')
        enter_path(source)
        click('input[aria-label="Markera År 2027.txt"]');click('input[aria-label="Markera Mapp med mellanrum"]')
        add_selected();wait_text('Kontrollera och komprimera')
        archive=base/'ny mapp'/'Årsarkiv.zip';enter('#output-path',str(archive))
        # Back/Edit keeps the selected two files and chosen output name.
        text_button('Tillbaka','.desktop-quick-compress button')
        eventually(lambda:js('return document.querySelectorAll(".file-item input:checked").length===2'))
        add_selected()
        assert js('return document.querySelector("#output-path").value')==str(archive)
        text_button('Komprimera nu');wait_text('Klart!')
        assert archive.exists() and archive.stat().st_size>0,archive
        text_button('Visa arkiv');wait_text('År 2027.txt');text_button('Packa upp allt')
        out=base/'ny destination';enter('#extract-path',str(out));text_button('Packa upp','.destination button');wait_text('Klart!')
        for name,data in fixture.items():
            assert hashlib.sha256((out/name).read_bytes()).digest()==hashlib.sha256(data).digest(),name
        assert (out/'Mapp med mellanrum'/'Tom').is_dir()
        # Existing output collision must offer a numbered copy without changing the original bytes.
        original=archive.read_bytes()
        text_button('Tillbaka till start');text_button('Skapa arkiv')
        enter_path(source)
        click('input[aria-label="Markera År 2027.txt"]');click('input[aria-label="Markera Mapp med mellanrum"]')
        add_selected();enter('#output-path',str(archive));text_button('Komprimera nu');wait_text('Arkivet finns redan')
        text_button('Avbryt','.flux-conflict button');assert js('return document.querySelector("#output-path").value')==str(archive)
        text_button('Komprimera nu');button_contains('Behåll båda','.flux-conflict button');wait_text('Klart!')
        assert archive.read_bytes()==original and archive.with_name('Årsarkiv (1).zip').exists()
        # Reopen the same directory through the actual file browser; check rename and quick extraction.
        text_button('Tillbaka till start');text_button('Filer','.top-nav button')
        enter_path(archive.parent)
        menu_for('Årsarkiv.zip');text_button('Öppna','.native-context button')
        eventually(lambda:visible('dialog.native-archive-browser[open]'))
        button_contains('År 2027.txt','.native-archive-row')
        # GTK/WebKit does not necessarily transfer keyboard focus after a
        # mouse click. Ensure the actual selected archive member owns focus;
        # use its explicit visible Preview action to open it without extracting.
        eventually(lambda:js('return document.activeElement?.classList.contains("native-archive-row") && document.activeElement?.getAttribute("aria-pressed")==="true"'))
        text_button('Förhandsvisa','dialog.native-archive-browser[open] .native-footer button')
        eventually(lambda:visible('dialog.native-quick-look[open]'))
        eventually(lambda:js('return document.querySelector("dialog.native-quick-look[open] pre")?.innerText')==fixture['År 2027.txt'].decode())
        click('dialog.native-quick-look[open] button[aria-label="Stäng"]')
        click('dialog.native-archive-browser[open] button[aria-label="Stäng"]')
        print('PASS archive as folder and actual on-demand text preview',flush=True)
        menu_for('Årsarkiv.zip');text_button('Byt namn','.native-context button')
        native_manage('Byt namn','Omdöpt arkiv.zip')
        renamed=archive.with_name('Omdöpt arkiv.zip');eventually(lambda:renamed.exists());assert not archive.exists();assert renamed.read_bytes()==original;print('PASS Unicode archive rename and byte preservation',flush=True)
        menu_for('Omdöpt arkiv.zip');text_button('Packa upp','.native-context button')
        out2=base/'snabb uppackning';enter('#extract-path',str(out2));text_button('Packa upp','.destination button');wait_text('Klart!')
        for name,data in fixture.items(): assert (out2/name).read_bytes()==data
        text_button('Tillbaka till start');text_button('Filer','.top-nav button')
        enter_path(renamed.parent)
        menu_for('Omdöpt arkiv.zip');text_button('Ta bort','.native-context button')
        native_manage('Ta bort');eventually(lambda:not renamed.exists())
        assert (source/'År 2027.txt').read_bytes()==fixture['År 2027.txt']
        # Normal file-manager operations, using only on-screen actions in an isolated fixture.
        enter_path(source)
        click('button[aria-label="Ny mapp"]');native_manage('Ny mapp','Tillfällig mapp');sub=source/'Tillfällig mapp';eventually(sub.is_dir)
        click('button[aria-label="Ny fil"]');native_manage('Ny fil','tom fil.txt');empty=source/'tom fil.txt';eventually(empty.is_file);assert empty.stat().st_size==0
        menu_for('År 2027.txt');text_button('Kopiera','.native-context button');enter_path(sub)
        click('button[aria-label="Klistra in"]');native_manage('Kopiera');copy=sub/'År 2027.txt';eventually(copy.is_file);assert copy.read_bytes()==fixture['År 2027.txt']
        # Existing destination is never replaced implicitly. Keep Both retains both bytes.
        click('button[aria-label="Klistra in"]');native_manage('Kopiera')
        text_button('Behåll båda','dialog.native-manage-dialog[open] button')
        duplicate=sub/'År 2027 (1).txt';eventually(duplicate.is_file);assert duplicate.read_bytes()==copy.read_bytes()==fixture['År 2027.txt']
        menu_for('År 2027 (1).txt');text_button('Ta bort','.native-context button');native_manage('Ta bort');eventually(lambda:not duplicate.exists())
        menu_for('År 2027.txt');text_button('Klipp ut','.native-context button');enter_path(source)
        click('button[aria-label="Klistra in"]');native_manage('Flytta')
        text_button('Behåll båda','dialog.native-manage-dialog[open] button')
        moved=source/'År 2027 (1).txt';eventually(moved.is_file);assert moved.read_bytes()==fixture['År 2027.txt'];eventually(lambda:not copy.exists())
        menu_for('Tillfällig mapp');text_button('Ta bort','.native-context button');native_manage('Ta bort');eventually(lambda:not sub.exists())
        assert (source/'År 2027.txt').read_bytes()==fixture['År 2027.txt']
        print('PASS normal file operations, clipboard transfer, explicit keep-both and source preservation')
        print('PASS archive rename, direct extraction and delete on installed GUI')
        print('PASS installed Tauri GUI' ,os.environ.get('GDK_BACKEND'), 'ZIP, selected file+folder, Unicode, automatic destination, byte hashes, empty directory')
except Exception:
    if session:
        try:
            print("Visible UI at failure:\n"+js("return document.body.innerText.slice(0,8000)"),file=sys.stderr)
        except Exception: pass
    raise
finally:
    if session:
        try: call('DELETE',f'/session/{session}')
        except Exception: pass
    driver.terminate()
    try: driver.wait(timeout=10)
    except subprocess.TimeoutExpired: driver.kill()

    if startup_fixture: startup_fixture.cleanup()
