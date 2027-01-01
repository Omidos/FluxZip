import {useEffect,useRef,useState} from "react";
import {isTauri} from "../api";
import "./cleanWeb.css";

type BrowserId="chrome"|"edge"|"firefox"|"brave"|"safari";
type Detection="registration_found"|"candidate_file_found"|"not_found_at_known_locations"|"unverified"|"unsupported";
type BrowserHint={id:BrowserId;detection:Detection};
const browsers:{id:BrowserId;name:string}[]=[
  {id:"chrome",name:"Chrome"},{id:"edge",name:"Microsoft Edge"},{id:"firefox",name:"Firefox"},{id:"brave",name:"Brave"},{id:"safari",name:"Safari"},
];
const statusText=(d:Detection|undefined,sv:boolean)=>{
  if(d==="registration_found")return sv?"Appregistrering hittad":"App registration found";
  if(d==="candidate_file_found")return sv?"Programfil hittad på känd plats":"Candidate program file found";
  if(d==="not_found_at_known_locations")return sv?"Inte hittad på kontrollerade platser":"Not found at checked locations";
  if(d==="unsupported")return sv?"Identifiering stöds inte":"Detection not supported";
  if(d==="unverified")return sv?"Kunde inte verifieras":"Could not verify";
  return sv?"Inte kontrollerad":"Not checked";
};
const guides:Record<Exclude<BrowserId,"safari">,{sv:string;en:string;choiceSv:string;choiceEn:string}>={
  chrome:{sv:"Öppna Chrome. Välj menyn med tre punkter och sedan Radera webbinformation.",en:"Open Chrome. From the three-dot menu, choose the browsing-data deletion view.",choiceSv:"Cachade bilder och filer",choiceEn:"Cached images and files"},
  edge:{sv:"Öppna Edge. Gå till Inställningar → Sekretess, sökning och tjänster → Rensa webbläsardata. Öppna valet av data.",en:"Open Edge. Go to Settings, then Privacy, search and services, and open the browsing-data selection.",choiceSv:"Cachelagrade bilder och filer",choiceEn:"Cached images and files"},
  firefox:{sv:"Öppna Firefox. Gå till Inställningar → Sekretess och säkerhet → Kakor och webbplatsdata. Öppna rutan för att rensa data.",en:"Open Firefox. In Settings, Privacy & Security, locate Cookies and Site Data and open its clear-data dialog.",choiceSv:"Tillfälligt cachade filer och sidor",choiceEn:"Temporary cached files and pages"},
  brave:{sv:"Öppna Brave. I Inställningar, öppna Historik och vyn för att rensa webbinformation.",en:"Open Brave. From Settings, open History and the browsing-data clearing view.",choiceSv:"Cachade bilder och filer (Cached files)",choiceEn:"Cached files / images and files"},
};

export function BrowserCleanupGuide({id,sv,os}:{id:BrowserId;sv:boolean;os?:string}){
  if(id==="safari")return <div className="clean-web-guide" role="note">
    <strong>{sv?"Ingen säker cache-enbart-väg verifierad för Safari":"No verified cache-only route for Safari"}</strong>
    <p>{sv?"Safaris webbplatsdata kan inkludera kakor och lokal lagring; historik kan synkroniseras via iCloud. Använd inte rensning av historik eller webbplatsdata som ersättning för enbart cache. Clean Web gör ingen rensning.":"Safari website data may include cookies and local storage, and history may sync through iCloud. Do not substitute history or website-data removal for cache-only cleanup. Clean Web performs no cleanup."}</p>
  </div>;
  if(!["linux","windows","macos"].includes(os??""))return <p role="status">{sv?"Den här guiden gäller datorwebbläsare. Mobil eller okänd plattform stöds inte.":"This guide is for desktop browsers; mobile or unknown platforms are not supported."}</p>;
  const g=guides[id];
  return <div className="clean-web-guide">
    <h3>{sv?"Gör så här i webbläsaren":"In the browser"}</h3>
    <ol>
      <li>{sv?g.sv:g.en}</li>
      <li>{sv?"Bekräfta att det är rätt lokal profil. Om synkronisering, organisationens policy eller målprofil är oklar, stäng rutan utan att rensa. Ändra inte synkronisering eller policy här.":"Confirm the intended local profile. If sync, organizational policy or the target profile is unclear, close without clearing. Do not change sync or policy here."}</li>
      <li>{sv?"Välj minsta tidsintervall som behövs. Avmarkera alla datatyper utom ":"Choose the shortest necessary time range. Deselect every category except "}<strong>{sv?g.choiceSv:g.choiceEn}</strong>{sv?". Om ett separat cacheval saknas, avbryt.":". If cache cannot be selected separately, cancel."}</li>
      <li>{sv?"Granska webbläsarens egna konsekvenser och uppskattningar. Endast du kan välja att bekräfta i dess rensningsruta.":"Review the browser’s own consequences and estimates. Only you can decide to confirm in its cleanup dialog."}</li>
    </ol>
    <p>{sv?"Webbsidor kan behöva hämta innehåll på nytt. Lokalt offlineinnehåll går inte alltid att återställa; avbryt vid osäkerhet.":"Pages may need to reload content. Some offline information may not be recoverable; cancel if unsure."}</p>
  </div>;
}

export function CleanWebDialog({sv,os,close,back}:{sv:boolean;os?:string;close:()=>void;back:()=>void}){
  const dialog=useRef<HTMLDialogElement>(null);
  const mounted=useRef(true);
  const [results,setResults]=useState<BrowserHint[]|null>(null);
  const [busy,setBusy]=useState(false);
  const [error,setError]=useState(false);
  const [selected,setSelected]=useState<BrowserId|null>(null);
  const supported=isTauri()&&(os==="linux"||os==="windows");
  useEffect(()=>{
    mounted.current=true;
    const el=dialog.current;if(el&&!el.open)el.showModal();
    return()=>{mounted.current=false;if(el?.open)el.close()};
  },[]);
  const identify=async()=>{
    if(!supported||busy)return;
    setBusy(true);setError(false);setResults(null);setSelected(null);
    try{
      const {invoke}=await import("@tauri-apps/api/core");
      const found=await invoke<BrowserHint[]>("clean_web_detect");
      if(mounted.current)setResults(found);
    }catch{if(mounted.current)setError(true)}
    finally{if(mounted.current)setBusy(false)}
  };
  return <dialog ref={dialog} className="file-dialog clean-web-dialog" aria-label="Clean Web" onCancel={e=>{e.preventDefault();close()}}>
    <header className="clean-web-heading">
      <h2>Clean Web</h2>
      <div><button type="button" className="btn ghost" onClick={back}>CleanDisk</button><button type="button" className="btn ghost" onClick={close}>{sv?"Stäng":"Close"}</button></div>
    </header>
    <p className="clean-web-policy">{sv?"Säker guide till webbläsarens egna cacheval. FluxFiles läser inga profiler, historik, cookies eller webbplatsdata, startar ingen webbläsare och raderar ingenting.":"Safe guide to the browser’s own cache options. FluxFiles reads no profiles, history, cookies or website data, launches no browser, and deletes nothing."}</p>
    {supported?<button type="button" className="btn secondary" disabled={busy} onClick={()=>void identify()}>{busy?(sv?"Kontrollerar…":"Checking…"):(sv?"Identifiera webbläsare":"Identify browsers")}</button>:<p role="status">{sv?"Identifiering stöds bara i nativeappen på Linux och Windows. Manuell datorguide kan visas utan identifiering.":"Detection is supported only in the native Linux and Windows app. A manual desktop guide is available without detection."}</p>}
    {error&&<p role="alert">{sv?"Identifiering kunde inte genomföras. Välj webbläsare manuellt.":"Detection could not finish. Choose a browser manually."}</p>}
    {results&&<p role="status">{sv?"Resultatet visar endast appregistreringar eller kända programfiler, inte installerad version, aktiva profiler, åtkomst, synk eller policy. En saknad träff bevisar inte att webbläsaren saknas.":"Results are only app-registration or known-file hints, not verified installation version, active profile, access, synchronization or policy. No match does not prove a browser is absent."}</p>}
    <div className="clean-web-browsers" role="group" aria-label={sv?"Välj webbläsare manuellt":"Choose browser manually"}>
      {browsers.map(b=><button type="button" key={b.id} className="clean-web-browser btn secondary" aria-pressed={selected===b.id} onClick={()=>setSelected(b.id)}>
        <span><strong>{b.name}</strong><small>{statusText(results?.find(r=>r.id===b.id)?.detection,sv)}</small></span><span>{sv?"Visa guide":"Show guide"}</span>
      </button>)}
    </div>
    {selected&&<BrowserCleanupGuide id={selected} sv={sv} os={os}/>}
    <aside className="clean-web-protected">
      <strong>{sv?"Skydda dessa data":"Keep these data"}</strong>
      <p>{sv?"Historik (inklusive synkroniserad historik), cookies, webbplatsdata, IndexedDB, offlineinnehåll, öppna sessioner, hämtade filer, bokmärken, lösenord, passkeys och autofyll. Välj aldrig automatisk rensning vid stängning.":"History (including synced history), cookies, site data, IndexedDB, offline content, open sessions, downloaded files, bookmarks, passwords, passkeys and autofill. Never enable automatic cleanup on exit."}</p>
      <p>{sv?"Profiler, synk och organisationspolicy kan inte verifieras här. Ingen uppskattning av frigörbart utrymme. 0 byte har raderats av FluxFiles.":"Profile, sync and organizational policy cannot be verified here. No space-saving estimate. FluxFiles has deleted 0 bytes."}</p>
    </aside>
  </dialog>;
}
