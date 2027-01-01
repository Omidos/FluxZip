import {useEffect,useRef,useState} from "react";
import {isTauri} from "../api";
export function FluxProtectLauncher({sv,disabled,os}:{sv:boolean;disabled:boolean;os?:string}){
 const [open,setOpen]=useState(false);
 if(!isTauri()||os!=="linux")return null;
 return <><button type="button" className="nav-tab" disabled={disabled} onClick={()=>setOpen(true)}>FluxProtect</button>
 {open&&<FluxProtectDialog sv={sv} close={()=>setOpen(false)}/>}</>;
}
type Invoke=typeof import("@tauri-apps/api/core").invoke;
type Operation={id:string;cancelled:boolean;invoke?:Invoke};
function sendCancel(operation:Operation){
 operation.cancelled=true;
 // No IPC if the import/run has not started yet. The caller checks this flag.
 return operation.invoke?.<boolean>("cancel_fluxprotect",{id:operation.id});
}
function FluxProtectDialog({sv,close}:{sv:boolean;close:()=>void}){
 const password=useRef<HTMLInputElement>(null);
 const active=useRef<Operation|null>(null);
 const mounted=useRef(false);
 useEffect(()=>{
  mounted.current=true;
  return ()=>{
   mounted.current=false;
   const operation=active.current;
   if(operation){active.current=null;void sendCancel(operation)?.catch(()=>{})}
  };
 },[]);
 const [busy,setBusy]=useState(false);
 const [message,setMessage]=useState("");
 const [failed,setFailed]=useState(false);
 const say=(en:string,se:string)=>sv?se:en;
 async function run(kind:"backup"|"restore"){
  if(active.current||!password.current)return;
  let secret=password.current.value;password.current.value="";
  if(!secret||new TextEncoder().encode(secret).length>1024||(kind==="backup"&&Array.from(secret).length<20)){
   secret="";setFailed(true);setMessage(say("Use a unique random passphrase of at least 20 characters for a backup.","Använd ett unikt slumpmässigt lösenord på minst 20 tecken för säkerhetskopian."));return;
  }
  const operation:Operation={id:crypto.randomUUID(),cancelled:false};
  active.current=operation;setBusy(true);setFailed(false);setMessage(say("Choose source and new destination in native dialogs.","Välj källa och nytt mål i systemets dialoger."));
  const current=()=>mounted.current&&active.current===operation;
  try{
   const {invoke}=await import("@tauri-apps/api/core");
   if(!current()||operation.cancelled)return;
   operation.invoke=invoke;
   const pending=invoke<{directorySynced:boolean}|null>("run_fluxprotect",{kind,id:operation.id,password:secret,swedish:sv});
   secret="";
   const result=await pending;
   if(!current())return;
   setMessage(result===null?say("Selection cancelled.","Valet avbröts."):result.directorySynced?say("Verified output written; existing files preserved.","Verifierad fil sparad; befintliga filer bevarade."):say("Verified output written, but directory durability could not be confirmed.","Verifierad fil sparad, men mappens beständighet kunde inte bekräftas."));
  }catch(e){
   if(!current())return;
   // Never stringify raw exceptions; they may contain private information.
   const code=typeof e==="object"&&e!==null&&"code" in e?String(e.code):"";
   setFailed(true);
   setMessage(code==="cancelled"?say("Cancelled.","Avbruten."):code==="cleanup_incomplete"?say("Temporary plaintext cleanup failed. No output published; sensitive bytes may remain in /dev/shm.","Rensning av tillfällig klartext misslyckades. Ingen fil publicerad; känsliga byte kan finnas kvar i /dev/shm."):code==="already_exists"?say("Choose a new filename; existing destination preserved.","Välj ett nytt filnamn; befintligt mål bevarat."):code==="wrong_password"?say("Wrong password or damaged snapshot.","Fel lösenord eller skadad säkerhetskopia."):code==="state_error"?say("Output published; completion state not confirmed.","Fil publicerad; slutstatus kunde inte bekräftas."):say("Could not complete safely. Check file size, filesystem and password.","Kunde inte slutföra säkert. Kontrollera filstorlek, filsystem och lösenord."));
  }finally{secret="";if(current()){active.current=null;setBusy(false)}}
 }
 async function cancel(){
  const operation=active.current;if(!operation)return;
  const current=()=>mounted.current&&active.current===operation;
  try{
   const request=sendCancel(operation);
   if(!request){if(current())setMessage(say("Cancelled before starting.","Avbruten före start."));return}
   // A false response can mean a delayed run or completed output. Native
   // tombstones block a delayed matching run; never claim it was cancelled.
   const ok=await request;
   if(current())setMessage(ok?say("Cancellation requested. Close any native picker.","Avbrott begärt. Stäng eventuell systemdialog."):say("Cancellation requested before start or after completion. Check the final result.","Avbrott begärt före start eller efter slutförande. Kontrollera slutstatus."));
  }catch{if(current())setMessage(say("Cancellation not accepted; output may be committing.","Avbrott ej godkänt; filen kan vara på väg att publiceras."))}
 }
 return <dialog className="file-dialog" aria-label="FluxProtect" ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={event=>{event.preventDefault();if(busy)void cancel();else close()}}>
  <header><h2>FluxProtect</h2><button className="btn ghost" type="button" disabled={busy} onClick={close}>{say("Close","Stäng")}</button></header>
  <p>{say("Linux pilot: back up one local file up to 4 MiB to a new encrypted ZIP. Restore only to a new file. No overwrite.","Linuxpilot: säkerhetskopiera en lokal fil upp till 4 MiB till en ny krypterad ZIP. Återställ endast till en ny fil. Ingen överskrivning.")}</p>
  <p>{say("Use a unique randomly generated long passphrase. ZIP AES uses legacy password derivation, and temporary plaintext in RAM-backed storage may swap or survive a crash. Not for highly sensitive files. Passwords are not saved; keep yours separately.","Använd ett unikt slumpmässigt långt lösenord. ZIP AES använder äldre lösenordshärledning, och tillfällig klartext i RAM-baserad lagring kan växlas ut eller bli kvar vid krasch. Inte för mycket känsliga filer. Lösenord sparas inte; förvara ditt separat.")}</p>
  <label>{say("Passphrase","Lösenord")}<input type="password" autoComplete="off" autoCapitalize="none" spellCheck={false} ref={password} maxLength={1024} disabled={busy}/></label>
  <div className="clean-disk-actions"><button type="button" className="btn primary" disabled={busy} onClick={()=>void run("backup")}>{say("Create version","Skapa version")}</button>
  <button type="button" className="btn secondary" disabled={busy} onClick={()=>void run("restore")}>{say("Restore copy","Återställ kopia")}</button>
  {busy&&<button type="button" className="btn ghost" onClick={()=>void cancel()}>{say("Cancel","Avbryt")}</button>}</div>
  {busy&&<progress aria-label={say("Working","Arbetar")}/>}
  {message&&<p role={failed?"alert":"status"}>{message}</p>}
 </dialog>
}
