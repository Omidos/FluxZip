export const MAX_SEARCH_SOURCE=512*1024;
export const MAX_QUERY=256;
export const MAX_MATCHES=512;
export type SourceMatch={start:number;end:number};
export function findSourceMatches(source:string,query:string,matchCase:boolean):{matches:SourceMatch[];limited:boolean}{
 if(!query||query.length>MAX_QUERY||source.length>MAX_SEARCH_SOURCE)return {matches:[],limited:source.length>MAX_SEARCH_SOURCE||query.length>MAX_QUERY};
 // Literal only. Unicode-aware regex uses actual match length and offset,
 // unlike lowercasing the entire string (which can change Unicode lengths).
 const pattern=query.replace(/[.*+?^${}()|[\]\\]/g,"\\$&");
 const regex=new RegExp(pattern,matchCase?"gu":"giu");
 const matches:SourceMatch[]=[];
 for(const match of source.matchAll(regex)){
  if(matches.length===MAX_MATCHES)return {matches,limited:true};
  matches.push({start:match.index!,end:match.index!+match[0].length});
 }
 return {matches,limited:false};
}
