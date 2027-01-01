/**
 * Optional real-browser media regression. Run from apps/desktop with ffmpeg,
 * Chromium and Playwright installed; no downloads, permissions or network.
 * Sources are generated silence, not external media.
 * Uses the actual MediaPreview component, not a mock decoder or native IPC.
 */
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { mkdtempSync, rmSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { buildSync } from "esbuild";

const require=createRequire(import.meta.url);
const {chromium}=require("playwright");
const root=join(dirname(fileURLToPath(import.meta.url)),"..");
const temp=mkdtempSync(join(root,".media-test-"));
let server,browser;
try{
  const fixtures=[
    ["silent.wav","audio","audio/wav","anullsrc=r=44100:cl=mono",["-c:a","pcm_s16le"]],
    ["silent.mp3","audio","audio/mpeg","anullsrc=r=44100:cl=mono",["-c:a","libmp3lame"]],
  ];
  for(const [name,,,source,args] of fixtures){
    const result=spawnSync("ffmpeg",["-hide_banner","-loglevel","error","-f","lavfi","-i",source,"-t","0.6",...args,join(temp,name)],{encoding:"utf8"});
    assert.equal(result.status,0,result.stderr);
  }
  writeFileSync(join(temp,"entry.tsx"),`
    import React from "react";import {createRoot} from "react-dom/client";
    import {MediaPreview} from "../src/components/MediaPreview";
    const root=createRoot(document.getElementById("root")!);
    const realCreate=URL.createObjectURL.bind(URL),realRevoke=URL.revokeObjectURL.bind(URL);
    (window as any).created=[];(window as any).revoked=[];
    URL.createObjectURL=(blob)=>{const u=realCreate(blob);(window as any).created.push(u);return u;};
    URL.revokeObjectURL=(u)=>{(window as any).revoked.push(u);realRevoke(u);};
    let serial=0;
    (window as any).showMedia=(kind,mime,bytes,name)=>root.render(<MediaPreview key={++serial} mime={mime} bytes={bytes} sv={false} name={name}/>);
    (window as any).closeMedia=()=>root.render(null);
  `);
  buildSync({entryPoints:[join(temp,"entry.tsx")],bundle:true,outfile:join(temp,"app.js"),logLevel:"silent"});
  const html='<html><head><link rel="stylesheet" href="/app.css"></head><body><main id="root" class="native-quick-look"></main><script src="/app.js"></script></body></html>';
  const csp="default-src 'self'; img-src 'self' data:; media-src blob:; style-src 'self' 'unsafe-inline'; connect-src ipc: http://ipc.localhost https://api.github.com";
  server=createServer((req,res)=>{
    res.setHeader("Content-Security-Policy",csp);
    if(req.url==="/app.js"){res.setHeader("Content-Type","text/javascript");res.end(readFileSync(join(temp,"app.js")));}
    else if(req.url==="/app.css"){res.setHeader("Content-Type","text/css");res.end(readFileSync(join(temp,"app.css")));}
    else if(req.url==="/"){res.setHeader("Content-Type","text/html");res.end(html);}
    else {res.statusCode=404;res.end();}
  });
  await new Promise(resolve=>server.listen(0,"127.0.0.1",resolve));
  const origin=`http://127.0.0.1:${server.address().port}`;
  browser=await chromium.launch({executablePath:process.env.CHROMIUM_PATH||(existsSync(chromium.executablePath())?chromium.executablePath():"/usr/bin/chromium"),headless:true,args:["--no-sandbox","--disable-dev-shm-usage"]});
  const page=await browser.newPage({viewport:{width:844,height:390}});
  const external=[];
  page.on("request",r=>{if(!r.url().startsWith(origin)&&!r.url().startsWith("blob:"))external.push(r.url());});
  await page.goto(origin);
  const supported=[];
  for(const [name,kind,mime] of fixtures){
    const canPlay=await page.evaluate(([kind,mime])=>document.createElement(kind).canPlayType(mime)!=="",[kind,mime]);
    const bytes=Array.from(readFileSync(join(temp,name)));
    await page.evaluate(([kind,mime,bytes,name])=>window.showMedia(kind,mime,bytes,name),[kind,mime,bytes,name]);
    if(!canPlay){
      await page.getByRole("alert").waitFor();
      console.log("Device codec unsupported (honest fallback):",name);
      continue;
    }
    const el=page.locator(kind);
    await el.waitFor();
    await page.waitForFunction(kind=>document.querySelector(kind)?.readyState>=1,kind);
    const metadata=await el.evaluate(e=>({src:e.src,duration:e.duration,paused:e.paused,controls:e.controls,autoplay:e.autoplay,w:e.videoWidth,h:e.videoHeight}));
    assert.ok(metadata.src.startsWith("blob:"));
    assert.ok(Number.isFinite(metadata.duration)&&metadata.duration>0.1);
    assert.ok(metadata.paused&&metadata.controls&&!metadata.autoplay);
    if(kind==="video")assert.deepEqual([metadata.w,metadata.h],[320,180]);
    await el.evaluate(e=>e.play());
    await page.waitForFunction(kind=>document.querySelector(kind)?.currentTime>0,kind);
    await page.evaluate(kind=>{window.previousMedia=document.querySelector(kind);window.closeMedia();},kind);
    await page.waitForFunction(u=>window.revoked.includes(u),metadata.src);
    assert.equal(await page.evaluate(()=>window.previousMedia.paused),true);
    assert.equal(await page.evaluate(()=>window.previousMedia.getAttribute("src")),null);
    supported.push(name);
    console.log("PASS actual decode, manual play, stop and URL revoke:",name);
  }
  assert.ok(supported.includes("silent.wav"),"WAV is mandatory for this Chromium fixture");
  // Navigate directly between two actual media sources without explicit close.
  await page.evaluate(bytes=>window.showMedia("audio","audio/wav",bytes,"one.wav"),Array.from(readFileSync(join(temp,"silent.wav"))));
  await page.waitForFunction(()=>document.querySelector("audio")?.readyState>=1);
  const old=await page.locator("audio").evaluate(e=>e.src);
  await page.evaluate(bytes=>{window.previousMedia=document.querySelector("audio");window.showMedia("audio","audio/wav",bytes,"two.wav");},Array.from(readFileSync(join(temp,"silent.wav"))));
  await page.waitForFunction(()=>document.querySelector("audio")?.readyState>=1);
  assert.ok(await page.evaluate(u=>window.revoked.includes(u)&&window.previousMedia.paused&&!window.previousMedia.hasAttribute("src"),old));
  // Disallowed MIME and malformed data cannot become arbitrary URLs.
  const before=await page.evaluate(()=>window.created.length);
  await page.evaluate(()=>window.showMedia("audio","https://example.invalid/evil.mp3",[0,1,2],"x"));
  await page.getByRole("alert").waitFor();
  assert.equal(await page.evaluate(()=>window.created.length),before);
  await page.evaluate(()=>window.showMedia("audio","audio/wav",[0,1,2],"corrupt.wav"));
  await page.getByRole("alert").waitFor();
  assert.match(await page.getByRole("alert").innerText(),/Could not decode/);
  await page.evaluate(()=>window.closeMedia());
  await page.waitForFunction(()=>window.created.length===window.revoked.length);
  assert.deepEqual(external,[]);
  console.log("PASS navigation cleanup, hostile MIME rejection, corrupt-media error, blob-only CSP, no external loads.");
}finally{
  if(browser)await browser.close();
  if(server)await new Promise(resolve=>server.close(resolve));
  rmSync(temp,{recursive:true,force:true});
}
