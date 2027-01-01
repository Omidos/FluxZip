import {useState,type Dispatch,type SetStateAction} from "react";
import type {CompressDraft} from "../compressDraft";
import {applyRecipe,compatibleRecipe,draftIssue,encodeRecipes,MAX_RECIPES,parseRecipes,recipeFromDraft,recipeKey,RECIPE_KEY,type CompressionRecipe,type RecipeIssue} from "../compressionRecipes";
import {formatBytes} from "../format";

export function compressionIssueText(issue:RecipeIssue,sv:boolean):string {
  const messages:Record<RecipeIssue,[string,string]>={
    tar_options:["TAR.ZST stöder inte lösenord eller delade arkiv. Välj ZIP/7z eller ta bort de alternativen under Avancerat.","TAR.ZST cannot use passwords or split volumes. Choose ZIP/7z or clear those options under Advanced."],
    mobile_split:["Delade arkiv stöds inte på Android.","Split archives are not supported on Android."],
    threads:["Det sparade trådantalet stöds inte på den här enheten.","The saved thread count is not available on this device."],
    password:["Ange ett lösenord som inte bara är blanksteg under Avancerat.","Enter a password that is not only whitespace under Advanced."],
    settings:["Komprimeringsinställningarna är inte giltiga.","The compression settings are invalid."],
  };
  return messages[issue][sv?0:1];
}
function description(r:CompressionRecipe,sv:boolean){
  const format=r.profile==="fast_zip"?"ZIP":r.profile==="smallest_7z"?"7z":"TAR.ZST";
  return [format,`${sv?"nivå":"level"} ${r.level}`,r.threads?`${r.threads} ${sv?"trådar":"threads"}`:"auto",
    ...(r.profile==="fast_zip"?[`${formatBytes(r.blockSize)} ${sv?"block":"blocks"}`]:[]),
    ...(r.volumeSize!==null?[`${formatBytes(r.volumeSize)} ${sv?"delar":"volumes"}`]:[]),
    ...(r.requirePassword?[sv?"lösenord krävs":"password required"]:[]),
    ...(r.encryptHeaders?[sv?"dolda namn":"hidden names"]:[])].join(" · ");
}
export function CompressionRecipePanel({draft,setDraft,sv,android,cpuCores,busy}:{draft:CompressDraft;setDraft:Dispatch<SetStateAction<CompressDraft>>;sv:boolean;android:boolean;cpuCores:number;busy:boolean}) {
  const [recipes,setRecipes]=useState(()=>{try{return parseRecipes(localStorage.getItem(RECIPE_KEY));}catch{return [];}});
  const [selected,setSelected]=useState("");
  const [message,setMessage]=useState("");
  const recipe=recipes.find(r=>recipeKey(r)===selected);
  const currentIssue=draftIssue(draft,android,cpuCores,false);
  function persist(next:CompressionRecipe[],key:string){
    try{localStorage.setItem(RECIPE_KEY,encodeRecipes(next));setRecipes(next);setSelected(key);return true;}
    catch{setMessage(sv?"Kunde inte spara recept på den här enheten.":"Could not save recipes on this device.");return false;}
  }
  function save(){
    if(busy)return;
    if(currentIssue){setMessage(compressionIssueText(currentIssue,sv));return;}
    const item=recipeFromDraft(draft,android,cpuCores);if(!item)return;
    const key=recipeKey(item);
    if(recipes.some(r=>recipeKey(r)===key)){setSelected(key);setMessage(sv?"Inställningarna är redan sparade.":"These settings are already saved.");return;}
    if(recipes.length>=MAX_RECIPES){setMessage(sv?"Ta bort ett sparat recept först.":"Remove a saved recipe first.");return;}
    if(persist([...recipes,item],key))setMessage(sv?"Recept sparat. Inga filer eller lösenord sparades.":"Recipe saved. No files or passwords were saved.");
  }
  function load(){
    if(busy||!recipe)return;
    const issue=compatibleRecipe(recipe,android,cpuCores);
    if(issue){setMessage(compressionIssueText(issue,sv));return;}
    setDraft(old=>applyRecipe(old,recipe));
    setMessage(sv?"Inställningar laddade. Kontrollera filerna och starta manuellt.":"Settings loaded. Review the files and start manually.");
  }
  function remove(){
    if(busy||!recipe)return;
    if(persist(recipes.filter(r=>recipeKey(r)!==selected),""))setMessage(sv?"Recept borttaget.":"Recipe removed.");
  }
  return <section className="field" aria-label={sv?"Sparade komprimeringsrecept":"Saved compression recipes"}>
    <label htmlFor="compression-recipe">{sv?"Komprimeringsrecept":"Compression recipes"}</label>
    <select id="compression-recipe" className="select-input" value={selected} disabled={busy} onChange={e=>{setSelected(e.target.value);setMessage("");}}>
      <option value="">{sv?"Välj sparade inställningar":"Choose saved settings"}</option>
      {recipes.map(r=><option key={recipeKey(r)} value={recipeKey(r)}>{description(r,sv)}</option>)}
    </select>
    <div className="btn-group" style={{flexWrap:"wrap"}}>
      <button type="button" className="btn secondary small" disabled={busy||!recipe} onClick={load}>{sv?"Ladda recept":"Load recipe"}</button>
      <button type="button" className="btn secondary small" disabled={busy} onClick={save}>{sv?"Spara inställningar":"Save settings"}</button>
      <button type="button" className="btn ghost small" disabled={busy||!recipe} onClick={remove}>{sv?"Ta bort recept":"Remove recipe"}</button>
    </div>
    <small className="muted-sm">{sv?"Högst sex recept. Endast komprimeringsval sparas lokalt, aldrig lösenord, filer eller mål. Ett laddat recept tar inte bort ett redan angivet lösenord. Ingen automatisk körning.":"Up to six recipes. Only compression options are saved locally, never passwords, files or destinations. Loading does not clear an already entered password. No automatic runs."}</small>
    {message&&<small role="status">{message}</small>}
  </section>;
}
