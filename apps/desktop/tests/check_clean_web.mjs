import assert from "node:assert/strict";
import {mkdtempSync,rmSync,readFileSync} from "node:fs";
import {dirname,join} from "node:path";
import {fileURLToPath} from "node:url";
import {createRequire} from "node:module";
import {buildSync} from "esbuild";
import React from "react";
import {renderToStaticMarkup} from "react-dom/server";

const dir=dirname(fileURLToPath(import.meta.url));
const temp=mkdtempSync(join(dir,".clean-web-test-"));
try{
  buildSync({entryPoints:[join(dir,"../src/components/CleanWebDialog.tsx")],outdir:temp,outExtension:{".js":".cjs"},bundle:true,packages:"external",platform:"node",format:"cjs",loader:{".css":"empty"},logLevel:"silent"});
  const require=createRequire(import.meta.url);
  const {CleanWebDialog,BrowserCleanupGuide}=require(join(temp,"CleanWebDialog.cjs"));
  const render=(component,props)=>renderToStaticMarkup(React.createElement(component,props));
  const options=render(CleanWebDialog,{sv:true,os:"windows",close(){},back(){}});
  for(const name of ["Chrome","Microsoft Edge","Firefox","Brave","Safari"])assert.match(options,new RegExp(name));
  assert.match(options,/Inte kontrollerad/);
  assert.match(options,/0 byte har raderats/);
  assert.match(options,/Identifiering stöds bara/);
  for(const id of ["chrome","edge","firefox","brave"]){
    for(const sv of [true,false]){
      const html=render(BrowserCleanupGuide,{id,sv,os:"linux"});
      assert.match(html,sv?/Avmarkera alla datatyper utom/:/Deselect every category except/);
      assert.match(html,sv?/synkronisering, organisationens policy/:/sync, organizational policy/);
      assert.match(html,sv?/Om ett separat cacheval saknas, avbryt/:/If cache cannot be selected separately, cancel/);
      assert.doesNotMatch(html,/<a\b|href=|<iframe|<script|<form|<input/);
      assert.doesNotMatch(html,/https?:\/\/|chrome:\/\/|edge:\/\/|brave:\/\/|about:/);
    }
  }
  const safari=render(BrowserCleanupGuide,{id:"safari",sv:true,os:"macos"});
  assert.match(safari,/Ingen säker cache-enbart-väg verifierad/);
  assert.match(safari,/iCloud/);
  assert.doesNotMatch(safari,/<ol>/);
  assert.match(render(BrowserCleanupGuide,{id:"chrome",sv:false,os:"android"}),/mobile or unknown platforms are not supported/);
  const source=readFileSync(join(dir,"../src/components/CleanWebDialog.tsx"),"utf8");
  assert.doesNotMatch(source,/window\.open|fetch\(|openUrl|openPath|clipboard|shell\./);
  assert.match(source,/invoke<BrowserHint\[\]>\("clean_web_detect"\)/);
  assert.match(source,/onClick=\{\(\)=>void identify\(\)\}/);
  const launcher=readFileSync(join(dir,"../src/components/CleanDiskLauncher.tsx"),"utf8");
  assert.match(launcher,/disabled=\{!!busy\|\|choosing\} onClick=\{web\}/);
  assert.match(launcher,/open==="web"&&<CleanWebDialog/);
  console.log("PASS actual CleanWeb React static rendering, browser-specific cache-only instructions, protected settings, unsupported states, explicit detection handoff, no cleanup/launch action.");
}finally{rmSync(temp,{recursive:true,force:true})}
