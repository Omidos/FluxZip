import {PROFILE_EXT,nameWithExtension,type CompressDraft} from "./compressDraft";
import type {CompressionProfile} from "./types";

// Only this deliberately small allowlist is stored. Paths, names, credentials,
// selected files, destinations and overwrite policies never enter a recipe.
export const RECIPE_KEY="fluxfiles-compression-recipes-v1";
export const MAX_RECIPES=6;
const MAX_JSON=4096;
const MiB=1024*1024;
const PROFILES=["fast_zip","smallest_7z","ultra_fast_zst"] as const;
const THREADS=[0,1,2,4,8,12,16];
const BLOCKS=[256*1024,512*1024,MiB,2*MiB,4*MiB,8*MiB];
const VOLUMES=[100*MiB,500*MiB,1024*MiB,4096*MiB];
export interface CompressionRecipe {
  profile:CompressionProfile; level:number; threads:number; blockSize:number;
  volumeSize:number|null; requirePassword:boolean; encryptHeaders:boolean;
}
const KEYS=["profile","level","threads","blockSize","volumeSize","requirePassword","encryptHeaders"];
export function validRecipe(value:unknown):value is CompressionRecipe {
  if(!value||typeof value!=="object"||Array.isArray(value))return false;
  const r=value as CompressionRecipe;
  return Object.keys(r).length===KEYS.length&&KEYS.every(k=>Object.hasOwn(r,k))&&
    PROFILES.includes(r.profile)&&Number.isInteger(r.level)&&r.level>=0&&r.level<=9&&
    THREADS.includes(r.threads)&&BLOCKS.includes(r.blockSize)&&
    (r.profile==="fast_zip"||r.blockSize===2*MiB)&&
    (r.volumeSize===null||VOLUMES.includes(r.volumeSize))&&
    typeof r.requirePassword==="boolean"&&typeof r.encryptHeaders==="boolean"&&
    (!r.encryptHeaders||(r.profile==="smallest_7z"&&r.requirePassword))&&
    (r.profile!=="ultra_fast_zst"||(!r.requirePassword&&r.volumeSize===null));
}
export function parseRecipes(raw:string|null):CompressionRecipe[]{
  if(!raw||raw.length>MAX_JSON)return [];
  try {const values:unknown=JSON.parse(raw);return Array.isArray(values)&&values.length<=MAX_RECIPES&&values.every(validRecipe)&&new Set(values.map(recipeKey)).size===values.length?values:[];}catch{return [];}
}
export function recipeKey(r:CompressionRecipe){return JSON.stringify([r.profile,r.level,r.threads,r.blockSize,r.volumeSize,r.requirePassword,r.encryptHeaders]);}
export function encodeRecipes(recipes:CompressionRecipe[]):string {
  if(recipes.length>MAX_RECIPES||!recipes.every(validRecipe)||new Set(recipes.map(recipeKey)).size!==recipes.length)throw Error("Invalid compression recipes");
  // Reconstruct rather than serializing arbitrary objects with extra properties.
  const raw=JSON.stringify(recipes.map(({profile,level,threads,blockSize,volumeSize,requirePassword,encryptHeaders})=>({profile,level,threads,blockSize,volumeSize,requirePassword,encryptHeaders})));
  if(raw.length>MAX_JSON)throw Error("Compression recipe limit exceeded");
  return raw;
}
export type RecipeIssue="tar_options"|"mobile_split"|"threads"|"password"|"settings";
export function draftIssue(draft:CompressDraft,android:boolean,cpuCores:number,requireEnteredPassword:boolean):RecipeIssue|null {
  const encrypted=draft.requirePassword||draft.password.length>0;
  if(draft.profile==="ultra_fast_zst"&&(encrypted||draft.volumeSize!==null))return "tar_options";
  if(android&&draft.volumeSize!==null)return "mobile_split";
  if(draft.threads!==0&&draft.threads>Math.max(1,cpuCores))return "threads";
  if(!validRecipe(recipeFields(draft)))return "settings";
  if(requireEnteredPassword&&encrypted&&!draft.password.trim())return "password";
  return null;
}
// This is shared with the live request: the hidden non-ZIP block control
// must not inherit a prior ZIP-only selection or diverge after recipe load.
export function compressionBlockSize(draft:CompressDraft):number {
  return draft.profile==="fast_zip"?draft.blockSize:2*MiB;
}
function recipeFields(draft:CompressDraft):CompressionRecipe {
  const requirePassword=draft.requirePassword||draft.password.length>0;
  return {profile:draft.profile,level:draft.level,threads:draft.threads,
    blockSize:compressionBlockSize(draft),volumeSize:draft.volumeSize,
    requirePassword,encryptHeaders:draft.profile==="smallest_7z"&&requirePassword&&draft.encryptHeaders};
}
export function recipeFromDraft(draft:CompressDraft,android:boolean,cpuCores:number):CompressionRecipe|null {
  return draftIssue(draft,android,cpuCores,false)?null:recipeFields(draft);
}
export function applyRecipe(draft:CompressDraft,recipe:CompressionRecipe):CompressDraft {
  if(!validRecipe(recipe))throw Error("Invalid compression recipe");
  // A loaded recipe cannot silently erase an existing password requirement or
  // the password entered for this run. Unsupported combinations fail at review.
  return {...draft,profile:recipe.profile,level:recipe.level,threads:recipe.threads,
    blockSize:recipe.blockSize,volumeSize:recipe.volumeSize,
    requirePassword:draft.requirePassword||recipe.requirePassword,
    encryptHeaders:recipe.requirePassword?recipe.encryptHeaders:draft.encryptHeaders,
    outputPath:draft.outputPath===null?null:nameWithExtension(draft.outputPath,PROFILE_EXT[recipe.profile]),
    overwrite:"error",showAdvanced:true};
}
export function compatibleRecipe(recipe:CompressionRecipe,android:boolean,cpuCores:number):RecipeIssue|null {
  if(!validRecipe(recipe))return "settings";
  if(android&&recipe.volumeSize!==null)return "mobile_split";
  if(recipe.threads>Math.max(1,cpuCores))return "threads";
  return null;
}
