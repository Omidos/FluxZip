import { useEffect, useRef, useState } from "react";
import { Icon } from "./Icon";
import { locationLabel, shownLocations, type QuickLocation } from "./quickLocations";

function storedHidden(): string[] {
  try {
    const value:unknown=JSON.parse(localStorage.getItem("fluxfiles-quick-hidden")??"[]");
    return Array.isArray(value)?value.filter((id):id is string=>typeof id==="string"):[];
  } catch {return []}
}

export function QuickAccess({sv, locations, loading, message, activePath, onNavigate, onOther}: {
  sv:boolean;
  locations:QuickLocation[];
  loading:boolean;
  message:string;
  activePath?:string;
  onNavigate:(path:string)=>void;
  onOther?:()=>void;
}) {
  const [open,setOpen]=useState(false);
  const [manage,setManage]=useState(false);
  const [hidden,setHidden]=useState(storedHidden);
  const [alphabetical,setAlphabetical]=useState(()=>{try{return localStorage.getItem("fluxfiles-quick-sort")==="name"}catch{return false}});
  const root=useRef<HTMLDivElement>(null),toggle=useRef<HTMLButtonElement>(null);
  const [copyMessage,setCopyMessage]=useState("");
  useEffect(()=>{
    if(!open)return;
    const dismiss=(event:PointerEvent)=>{if(!root.current?.contains(event.target as Node)){setOpen(false);setManage(false)}};
    const back=(event:Event)=>{
      event.preventDefault();event.stopImmediatePropagation();
      setOpen(false);setManage(false);setCopyMessage("");toggle.current?.focus();
    };
    document.addEventListener("pointerdown",dismiss);
    window.addEventListener("fluxzip:fileBack",back,true);
    return()=>{
      document.removeEventListener("pointerdown",dismiss);
      window.removeEventListener("fluxzip:fileBack",back,true);
    };
  },[open]);
  function close(focus=true){setOpen(false);setManage(false);setCopyMessage("");if(focus)toggle.current?.focus()}
  function toggleHidden(id:string){
    const value=hidden.includes(id)?hidden.filter(x=>x!==id):[...hidden,id];
    setHidden(value);
    try{localStorage.setItem("fluxfiles-quick-hidden",JSON.stringify(value))}catch{}
  }
  async function copyPath(path:string){
    try{
      if(!navigator.clipboard)throw new Error();
      await navigator.clipboard.writeText(path);
      setCopyMessage(sv?"Sökväg kopierad":"Path copied");
    }catch{setCopyMessage(sv?"Kunde inte kopiera. Markera sökvägen manuellt.":"Could not copy. Select the path manually.")}
  }
  const visible=shownLocations(locations,manage?[]:hidden,alphabetical,sv);
  return <div className="quick-access" ref={root} onBlur={event=>{
    if(event.relatedTarget instanceof Node&&!event.currentTarget.contains(event.relatedTarget))close(false);
  }} onKeyDown={event=>{
    if(!open)return;
    if(event.key==="Escape"){event.preventDefault();event.stopPropagation();close();return;}
    if(event.target instanceof HTMLSelectElement||event.target instanceof HTMLInputElement)return;
    if(event.key==="ArrowDown"||event.key==="ArrowUp"||event.key==="Home"||event.key==="End"){
      const buttons=Array.from(root.current?.querySelectorAll<HTMLButtonElement>(".quick-location-action:not(:disabled)")??[]);
      const i=buttons.indexOf(document.activeElement as HTMLButtonElement);
      const next=event.key==="Home"?0:event.key==="End"?buttons.length-1:
        event.key==="ArrowDown"?Math.min(buttons.length-1,i+1):i<0?buttons.length-1:Math.max(0,i-1);
      if(buttons[next]){event.preventDefault();event.stopPropagation();buttons[next].focus()}
    }
  }}>
    <button type="button" className="quick-access-toggle" ref={toggle} aria-expanded={open} aria-label={sv?"Snabbåtkomst":"Quick access"} onClick={()=>{if(open)close();else{setOpen(true);setCopyMessage("")}}}>
      <Icon name="folder" size={17}/><span>{sv?"Snabbåtkomst":"Quick access"}</span><Icon name="chevronDown" size={15}/>
    </button>
    {open&&<div className="quick-access-dropdown" role="group" aria-label={sv?"Snabbåtkomstens platser":"Quick access locations"}>
      <div className="quick-access-options">
        <label>{sv?"Sortera":"Sort"} <select value={alphabetical?"name":"system"} onChange={event=>{
          const sort=event.target.value;setAlphabetical(sort==="name");
          try{localStorage.setItem("fluxfiles-quick-sort",sort)}catch{}
        }}><option value="system">{sv?"Standard":"Default"}</option><option value="name">{sv?"Namn":"Name"}</option></select></label>
        <button type="button" onClick={()=>setManage(!manage)} aria-pressed={manage}>{sv?"Visa/dölj":"Show/hide"}</button>
      </div>
      {activePath&&activePath!=="storage"&&!activePath.startsWith("tree/")&&<div className="quick-access-current"><code>{activePath}</code>
        <button type="button" onClick={()=>void copyPath(activePath)}>{sv?"Kopiera":"Copy"}</button></div>}
      {copyMessage&&<p role="status">{copyMessage}</p>}
      {loading&&<p role="status">{sv?"Läser platser…":"Loading locations…"}</p>}
      {message&&<p role="alert">{message}</p>}
      {!loading&&!message&&!visible.length&&<p>{sv?"Inga platser visas.":"No visible locations."}</p>}
      {visible.map(row=><div className="quick-access-row" key={row.id}>
        <button type="button" className="quick-location-action" disabled={manage&&hidden.includes(row.id)}
          aria-current={row.path===activePath?"location":undefined} onClick={()=>{close();onNavigate(row.path)}}>
          <strong>{locationLabel(row,sv)}</strong><small>{row.path}</small>
        </button>
        {manage&&<label className="quick-access-hidden"><input type="checkbox" checked={!hidden.includes(row.id)} onChange={()=>toggleHidden(row.id)} aria-label={(sv?"Visa ":"Show ")+locationLabel(row,sv)}/></label>}
      </div>)}
      {onOther&&<button type="button" className="quick-location-action" onClick={()=>{close();onOther()}}>{sv?"Annan mapp (systemväljare)":"Other folder (system picker)"}</button>}
    </div>}
  </div>;
}
