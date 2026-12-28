import { Icon, type IconName } from "./Icon";
export function DesktopFileGlyph({kind, name, size}: {kind:string;name:IconName;size:number}) {
  if(kind==="folder") return <svg className="folder-art" width={size} height={size} viewBox="0 0 84 72" aria-hidden="true"><path className="folder-back" d="M5 11 Q5 5 13 5 H29 L41 15 H73 Q80 15 80 22 V59 Q80 65 73 65 H13 Q5 65 5 59Z"/><rect className="folder-front" x="5" y="19" width="75" height="46" rx="5"/><path className="folder-shine" d="M10 22H76" /></svg>;
  return <span className="file-art" style={{width:size,height:size}} aria-hidden="true"><svg width="100%" height="100%" viewBox="0 0 70 76"><path fill="#f3f5f8" stroke="#d7dce4" strokeWidth="1.5" d="M15 5H43L58 20V66Q58 72 52 72H15Q9 72 9 66V11Q9 5 15 5Z"/><path fill="#dce1e8" d="M43 5V20H58Z"/></svg>{kind==="pdf"?<span className="pdf-tag">PDF</span>:<Icon className={"file-art-detail "+kind} name={name} size={Math.round(size*.41)}/>}</span>;
}
