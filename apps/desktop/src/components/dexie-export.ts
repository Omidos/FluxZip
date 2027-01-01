import type {JsonNode} from "./json-tree";

/**
 * Recognize the documented Dexie export/import JSON version 1 envelope:
 * https://dexie.org/docs/ExportImport/dexie-export-import#json-format
 * This is a read-only view over the existing bounded JSON AST, NOT an
 * IndexedDB importer, Typeson reviver, storage adapter, or schema executor.
 */
export const DEXIE_MAX_STORES=64;
export const DEXIE_MAX_RECORDS=1000;
export const DEXIE_PAGE_SIZE=20;
export type ExportStore={name:string;schema:string;declaredRows:string;inbound:boolean;records:JsonNode[]};
export type DexieExport={name:string;version:string;stores:ExportStore[]};
export type DexieRecognition={kind:"unknown"}|{kind:"invalid"|"limit"}|{kind:"dexie";database:DexieExport};
class InvalidEnvelope extends Error {}
class ExportLimit extends Error {}

function fields(node:JsonNode|undefined):Map<string,JsonNode>{
 if(node?.kind!=="object")throw new InvalidEnvelope();
 const result=new Map<string,JsonNode>();
 for(const entry of node.children){
  if(result.has(entry.key))throw new InvalidEnvelope();
  result.set(entry.key,entry.value);
 }
 return result;
}
function string(node:JsonNode|undefined,max:number):string{
 if(node?.kind!=="string")throw new InvalidEnvelope();
 if(node.text.length>max)throw new ExportLimit();
 return node.text;
}
function array(node:JsonNode|undefined):JsonNode[]{
 if(node?.kind!=="array")throw new InvalidEnvelope();
 return node.children;
}
function rowCount(node:JsonNode|undefined):string{
 // Do not convert counts or record values to imprecise JavaScript numbers.
 if(node?.kind!=="number"||!/^\d+$/.test(node.text))throw new InvalidEnvelope();
 if(node.text.length>32)throw new ExportLimit();
 return node.text;
}
export function identifyDexieExport(root:JsonNode):DexieRecognition{
 if(root.kind!=="object"||!root.children.some(entry=>entry.key==="formatName"&&entry.value.kind==="string"&&entry.value.text==="dexie"))return {kind:"unknown"};
 try{
  const header=fields(root);
  const marker=header.get("formatName"),format=header.get("formatVersion");
  if(marker?.kind!=="string"||marker.text!=="dexie"||format?.kind!=="number"||format.text!=="1")throw new InvalidEnvelope();
  const data=fields(header.get("data"));
  const name=string(data.get("databaseName"),1024),version=data.get("databaseVersion");
  if(version?.kind!=="number"||!Number.isFinite(Number(version.text))||Number(version.text)<=0)throw new InvalidEnvelope();
  if(version.text.length>128)throw new ExportLimit();
  const tables=array(data.get("tables")),blocks=array(data.get("data"));
  if(tables.length>DEXIE_MAX_STORES||blocks.length>DEXIE_MAX_STORES)throw new ExportLimit();
  const metadata=new Map<string,{name:string;schema:string;declaredRows:string}>();
  for(const entry of tables){
   const f=fields(entry),storeName=string(f.get("name"),1024),schema=string(f.get("schema"),4096),declaredRows=rowCount(f.get("rowCount"));
   if(metadata.has(storeName))throw new InvalidEnvelope();
   metadata.set(storeName,{name:storeName,schema,declaredRows});
  }
  let total=0;
  const stores=new Map<string,ExportStore>();
  for(const entry of blocks){
   const f=fields(entry),storeName=string(f.get("tableName"),1024),meta=metadata.get(storeName),inbound=f.get("inbound");
   if(!meta||stores.has(storeName)||inbound?.kind!=="boolean")throw new InvalidEnvelope();
   const records=array(f.get("rows"));total+=records.length;
   if(total>DEXIE_MAX_RECORDS)throw new ExportLimit();
   // Rows stay inert encoded JSON. Outbound ordinary rows are [key,value].
   // Encoded exotic/Typeson records are still opaque (never revived).
   stores.set(storeName,{...meta,inbound:inbound.text==="true",records});
  }
  if(stores.size!==metadata.size)throw new InvalidEnvelope();
  // Preserve schema order even if the data arrays are ordered differently.
  return {kind:"dexie",database:{name,version:version.text,stores:[...metadata.keys()].map(key=>stores.get(key)!)}};
 }catch(error){return {kind:error instanceof ExportLimit?"limit":"invalid"};}
}
