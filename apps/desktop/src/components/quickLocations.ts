export interface QuickLocation {
  id: string;
  path: string;
  aliases: string[];
}

const labels: Record<string, [string,string]> = {
  home: ["Hem","Home"], downloads: ["Hämtade filer","Downloads"],
  documents: ["Dokument","Documents"], desktop: ["Skrivbord","Desktop"],
  pictures: ["Bilder","Pictures"], music: ["Musik","Music"], videos: ["Videor","Videos"],
  temp: ["Temp","Temp"], tmp: ["Tmp","Tmp"], "system-temp": ["Systemets temp","System temp"],
  "var-tmp": ["/var/tmp","/var/tmp"], local: ["Local","Local"], "local-env": ["Local","Local"],
  "local-low": ["LocalLow","LocalLow"], roaming: ["Roaming","Roaming"], "roaming-env": ["Roaming","Roaming"],
  "app-data": ["AppData","AppData"], "program-data": ["ProgramData","ProgramData"], "program-data-env": ["ProgramData","ProgramData"],
  startup: ["Autostart","Startup"], config: ["Konfiguration","Configuration"], data: ["Data","Data"],
  cache: ["Cache","Cache"], library: ["Library","Library"],
  "application-support": ["Application Support","Application Support"], preferences: ["Preferences","Preferences"],
};

export function locationLabel(location: QuickLocation, sv: boolean): string {
  const name=labels[location.id]?.[sv?0:1] ??
    (location.id.startsWith("storage-") ? (sv?"Delad lagring":"Shared storage") : location.path.split(/[\\/]/).filter(Boolean).at(-1)||location.path);
  return location.aliases.length ? name+" ("+location.aliases.join(" / ")+")" : name;
}

// Native results are still checked structurally; absence never invents a real directory.
export function validQuickLocations(value: unknown): QuickLocation[] {
  return Array.isArray(value)?value.filter((item):item is QuickLocation=>!!item&&typeof item.id==="string"&&item.id.length>0&&typeof item.path==="string"&&item.path.length>0&&Array.isArray(item.aliases)&&item.aliases.every((x:unknown)=>typeof x==="string")):[];
}

export function shownLocations(locations: QuickLocation[], hidden: readonly string[], alphabetical: boolean, sv: boolean) {
  const choices=locations.filter(row=>!hidden.includes(row.id));
  return alphabetical?choices.sort((a,b)=>locationLabel(a,sv).localeCompare(locationLabel(b,sv),sv?"sv-SE":"en")):choices;
}

export function withPinned(locations: QuickLocation[], pinned: string[]): QuickLocation[] {
  const combined=locations.slice();
  for(const path of pinned) {
    if(path&&!combined.some(row=>row.path===path))combined.push({id:"pinned:"+path,path,aliases:[]});
  }
  return combined;
}
