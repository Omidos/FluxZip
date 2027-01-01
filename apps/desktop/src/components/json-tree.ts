export const MAX_JSON_SOURCE=512*1024;
export const MAX_JSON_NODES=2000;
export const MAX_JSON_DEPTH=32;
export type JsonNode=
 | {kind:"object";children:{key:string;value:JsonNode}[]}
 | {kind:"array";children:JsonNode[]}
 | {kind:"string"|"number"|"boolean"|"null";text:string};
export type JsonTreeResult={ok:true;root:JsonNode}|{ok:false;reason:"invalid"|"limit"};
class InvalidJson extends Error {}
class JsonLimit extends Error {}

// Bounded, read-only JSON tree. Keep numeric lexemes and duplicate keys instead
// of casting to JavaScript numbers or assigning attacker-controlled object keys.
// JSON.parse is used exclusively to decode individual quoted strings.
export function parseJsonTree(source:string):JsonTreeResult{
 if(source.length>MAX_JSON_SOURCE)return {ok:false,reason:"limit"};
 let cursor=source.charCodeAt(0)===0xfeff?1:0,nodes=0;
 const ws=()=>{while(cursor<source.length&&/[ \t\r\n]/.test(source[cursor]))cursor++;};
 const eat=(character:string)=>{ws();if(source[cursor]!==character)throw new InvalidJson();cursor++;};
 const string=()=>{
  ws();if(source[cursor]!=='"')throw new InvalidJson();
  const start=cursor++;
  while(cursor<source.length){
   const ch=source[cursor++];
   if(ch==='"'){const value:unknown=JSON.parse(source.slice(start,cursor));if(typeof value!=="string")throw new InvalidJson();return value;}
   if(ch==="\\"){if(cursor>=source.length)throw new InvalidJson();cursor++;}
   else if(ch.charCodeAt(0)<32)throw new InvalidJson();
  }
  throw new InvalidJson();
 };
 const numeric=/-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/y;
 const value=(depth:number):JsonNode=>{
  ws();if(++nodes>MAX_JSON_NODES||depth>MAX_JSON_DEPTH)throw new JsonLimit();
  const next=source[cursor];
  if(next==="{"){
   cursor++;ws();const children:{key:string;value:JsonNode}[]=[];
   if(source[cursor]==="}"){cursor++;return {kind:"object",children};}
   for(;;){
    const key=string();eat(":");children.push({key,value:value(depth+1)});ws();
    if(source[cursor]==="}"){cursor++;return {kind:"object",children};}
    eat(",");
   }
  }
  if(next==="["){
   cursor++;ws();const children:JsonNode[]=[];
   if(source[cursor]==="]"){cursor++;return {kind:"array",children};}
   for(;;){children.push(value(depth+1));ws();if(source[cursor]==="]"){cursor++;return {kind:"array",children};}eat(",");}
  }
  if(next==='"')return {kind:"string",text:string()};
  for(const token of ["true","false","null"]){if(source.startsWith(token,cursor)){cursor+=token.length;return {kind:token==="null"?"null":"boolean",text:token};}}
  numeric.lastIndex=cursor;
  const number=numeric.exec(source);
  if(number){cursor=numeric.lastIndex;return {kind:"number",text:number[0]};}
  throw new InvalidJson();
 };
 try{const root=value(0);ws();if(cursor!==source.length)throw new InvalidJson();return {ok:true,root};}
 catch(error){return {ok:false,reason:error instanceof JsonLimit?"limit":"invalid"};}
}
export const isJsonFile=(name:string)=>/\.(?:json|geojson)$/i.test(name);
