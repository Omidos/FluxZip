import type { ArchiveFormat, CompressionProfile, OverwritePolicy } from "./types";
export const PROFILE_FORMAT: Record<CompressionProfile, ArchiveFormat> = {fast_zip:"zip",smallest_7z:"seven_zip",ultra_fast_zst:"tar_zst"};
export const PROFILE_EXT: Record<CompressionProfile,string> = {fast_zip:".zip",smallest_7z:".7z",ultra_fast_zst:".tar.zst"};
export const PROFILE_LEVEL: Record<CompressionProfile,number> = {fast_zip:6,smallest_7z:7,ultra_fast_zst:3};
export interface CompressDraft {
  step:number; destination:string; profile:CompressionProfile; level:number; threads:number;
  blockSize:number; volumeSize:number|null; password:string; requirePassword:boolean; encryptHeaders:boolean;
  overwrite:OverwritePolicy; showAdvanced:boolean; outputPath:string|null;
}
export function newCompressDraft():CompressDraft {return {step:0,destination:"downloads",profile:"fast_zip",level:6,threads:0,blockSize:2*1024*1024,volumeSize:null,password:"",requirePassword:false,encryptHeaders:true,overwrite:"error",showAdvanced:false,outputPath:null};}
export function baseName(path:string){return path.split(/[\\/]/).filter(Boolean).pop() || path;}
export function nameWithExtension(name:string,ext:string) {return name.replace(/\.(tar\.zst|zip|7z)$/i,"")+ext;}
export function archiveSuffix(name:string){return name.match(/\.(?:tar\.zst|tar\.gz|tar\.bz2|tar\.xz|zip|7z|zipx|rar|001|tar|gz|tgz|xz|txz|bz2|zst|tzst|iso|wim|cab)$/i)?.[0]??"";}
export function numberedName(path:string,index=1){const name=baseName(path),suffix=archiveSuffix(name);return path.slice(0,path.length-name.length)+(suffix?name.slice(0,-suffix.length):name)+` (${index})`+suffix;}
export function validLeaf(value:string){const s=value.trim();return !!s&&s!=="."&&s!==".."&&!/[\\/:\u0000-\u001f]/.test(s)&&!s.endsWith(".");}
