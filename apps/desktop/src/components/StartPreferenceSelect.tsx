import type { StartPreference } from "../startPreferences";
export function StartPreferenceSelect({sv,value,onChange}:{sv:boolean;value:StartPreference;onChange:(value:StartPreference)=>void}){
 return <label className="flux-start-preference">{sv?"Startvy":"Start view"}<select aria-label={sv?"Startvy":"Start view"} value={value} onChange={event=>onChange(event.target.value==="archive"?"archive":"files")}><option value="files">{sv?"Filhanterare":"File manager"}</option><option value="archive">{sv?"Arkivhantering":"Archive manager"}</option></select></label>;
}
