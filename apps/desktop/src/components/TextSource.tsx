import {useEffect,useMemo,useRef,useState,type ReactNode} from "react";
import {findSourceMatches,MAX_QUERY} from "./source-search";
import "./text-preview.css";

export function TextSource({source,sv,className=""}:{source:string;sv:boolean;className?:string}){
 const [query,setQuery]=useState("");
 const [matchCase,setMatchCase]=useState(false);
 const [selected,setSelected]=useState(0);
 const ref=useRef<HTMLElement|null>(null);
 const {matches,limited}=useMemo(()=>findSourceMatches(source,query,matchCase),[source,query,matchCase]);
 const current=matches.length?Math.min(selected,matches.length-1):0;
 const move=(delta:number)=>{if(matches.length)setSelected((current+delta+matches.length)%matches.length);};
 useEffect(()=>{if(matches.length)ref.current?.scrollIntoView?.({block:"nearest"});},[current,matches]);
 const text:ReactNode[]= [];
 let offset=0;
 for(let i=0;i<matches.length;i++){
  const m=matches[i];
  text.push(source.slice(offset,m.start),<mark key={m.start} ref={i===current?ref:undefined} className={i===current?"current-match":undefined}>{source.slice(m.start,m.end)}</mark>);
  offset=m.end;
 }
 text.push(source.slice(offset));
 return <section className="flux-text-source">
  <div className="flux-source-tools" role="group" aria-label={sv?"Sök i källtext":"Search source"}>
   <input type="search" aria-label={sv?"Sök i filen":"Search file"} placeholder={sv?"Sök i filen…":"Search file…"} value={query} maxLength={MAX_QUERY} onChange={event=>{setQuery(event.target.value);setSelected(0);}} onKeyDown={event=>{if(event.key==="Enter"){event.preventDefault();move(event.shiftKey?-1:1);}}}/>
   <label><input type="checkbox" checked={matchCase} onChange={event=>{setMatchCase(event.target.checked);setSelected(0);}}/>{sv?"Matcha skiftläge":"Match case"}</label>
   <button type="button" className="btn small secondary" disabled={!matches.length} onClick={()=>move(-1)} aria-label={sv?"Föregående träff":"Previous match"}>↑</button>
   <button type="button" className="btn small secondary" disabled={!matches.length} onClick={()=>move(1)} aria-label={sv?"Nästa träff":"Next match"}>↓</button>
   <span role="status">{query?(matches.length?`${current+1}/${matches.length}${limited?"+":""}`:(limited?(sv?"Sökgräns nådd":"Search limit reached"):(sv?"Inga träffar":"No matches"))):""}</span>
  </div>
  <pre className={className||"flux-source-content"} tabIndex={0}>{text}</pre>
 </section>;
}
