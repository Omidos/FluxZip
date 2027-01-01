import type {InputSummary} from "../types";
import {archiveSuffix} from "../compressDraft";

export type RenameOptions={
  prefix:string;suffix:string;find:string;replace:string;
  letterCase:"none"|"lower"|"upper";keepExtension:boolean;
  numbered:boolean;start:number;digits:number;addDate:boolean;date:string;
};
export const defaultRenameOptions=(date:string):RenameOptions=>({
  prefix:"",suffix:"",find:"",replace:"",letterCase:"none",keepExtension:true,
  numbered:false,start:1,digits:3,addDate:false,date,
});
export function portableRenameLeaf(name:string){
  const upper=name.split(".")[0].trim().toUpperCase();
  // Conservative portable basename rules. Native engine remains authoritative
  // for actual path identity, platform restrictions and external collisions.
  return Boolean(name.trim())&&name===name.trim()&&name!=="."&&name!==".."&&!/[\\/:<>"|?*\x00-\x1f\x7f]/.test(name)
    &&!/[. ]$/.test(name)&&!(/^(CON|NUL|PRN|AUX|CONIN\$|CONOUT\$|COM[0-9¹²³]|LPT[0-9¹²³])$/).test(upper)
    &&new TextEncoder().encode(name).length<=255;
}
export function batchRenamePlan(rows:InputSummary[],options:RenameOptions){
  const changes=rows.map((entry,i)=>{
    const dot=entry.isDir||!options.keepExtension?-1:entry.name.lastIndexOf(".");
    const compound=dot>0?archiveSuffix(entry.name):"";
    const ext=dot>0?(compound||entry.name.slice(dot)):"";
    let stem=ext?entry.name.slice(0,-ext.length):entry.name;
    // Literal (case-sensitive) search/replace; no regex or replacement syntax.
    if(options.find)stem=stem.split(options.find).join(options.replace);
    let after=options.prefix+stem+options.suffix;
    if(options.letterCase==="lower")after=after.toLowerCase();
    else if(options.letterCase==="upper")after=after.toUpperCase();
    if(options.addDate)after+="-"+options.date;
    if(options.numbered)after+="-"+String(options.start+i).padStart(options.digits,"0");
    after+=ext;
    return {entry,after,valid:portableRenameLeaf(after)};
  });
  const targets=changes.map(c=>c.after.normalize("NFC").toLowerCase());
  const reason=changes.length<2?"selection":changes.some(c=>!c.valid)?"invalid-name":
    new Set(targets).size!==changes.length?"duplicate-name":changes.every(c=>c.entry.name===c.after)?"unchanged":null;
  return {changes,reason,valid:reason===null};
}
