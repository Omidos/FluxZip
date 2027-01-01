import { useEffect, useRef } from "react";

/** Renderer holds only an opaque one-shot token. Native code owns consent and
 * the authoritative expiry. Local timer removes stale labels; errors fail
 * closed and require explicit reselection rather than silently retrying. */
export function useNativeScanSelection(kind:"duplicate"|"clean_disk"|"search",onExpire:()=>void){
  const token=useRef<string|null>(null);
  const timer=useRef<ReturnType<typeof setTimeout>|null>(null);
  const live=useRef(false);
  const expiry=useRef(onExpire);expiry.current=onExpire;
  const revoke=(value:string)=>void import("@tauri-apps/api/core")
    .then(({invoke})=>invoke(`revoke_${kind}_selection`,{token:value})).catch(()=>{});
  const take=()=>{
    if(timer.current!==null){clearTimeout(timer.current);timer.current=null}
    const value=token.current;token.current=null;return value;
  };
  const invalidate=()=>{const value=take();if(value)revoke(value)};
  useEffect(()=>{
    live.current=true;
    return()=>{live.current=false;invalidate()};
  },[kind]);
  const get=async()=>{
    if(!live.current)throw Error("Selection dialog closed.");
    if(token.current)return token.current;
    const {invoke}=await import("@tauri-apps/api/core");
    const fresh=await invoke<string>(`begin_${kind}_selection`);
    // If the dialog was removed during the IPC, never retain that grant.
    if(!live.current||token.current){revoke(fresh);throw Error("Selection dialog closed or changed.")}
    token.current=fresh;
    timer.current=setTimeout(()=>{
      if(token.current===fresh){invalidate();if(live.current)expiry.current()}
    },300_000);
    return fresh;
  };
  return {token,get,take,invalidate,revoke,isCurrent:(value:string)=>live.current&&token.current===value,isLive:()=>live.current};
}
