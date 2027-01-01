// Compile ../src/startPreferences.ts to CommonJS, then provide compiled file as argv[2].
const assert=require("node:assert/strict");
const h=require(process.argv[2]);
(async()=>{
 assert.equal(h.readStartPreference("archive"),"archive");
 assert.equal(h.readStartPreference("invalid"),"files");
 assert.deepEqual(h.resolveStartup(false,"files","private.zip"),{kind:"preview"});
 assert.deepEqual(h.resolveStartup(true,"files","launch.zip"),{kind:"archive-file",path:"launch.zip"});
 assert.deepEqual(h.resolveStartup(true,"archive",null),{kind:"archive"});
 const layout=h.readLayout(JSON.stringify({dual:true,grid:false,activePane:1,places:[["downloads","/private/x"],["documents"]],selected:[99,0]}),true);
 assert.equal(layout.places[0][1],null);
 assert.equal(layout.selected[0],1);
 const r=h.initialTabs(layout);
 assert.equal(r.activePane,1);
 assert.equal(h.defaultPanePath(0,r.tabs[0][1]),null);
 assert.equal(h.defaultPanePath(1,r.tabs[1][0]),"documents");
 r.tabs[0][0].path="/fixture/home/Downloads";
 r.tabs[1][0].path="/fixture/private/data";
 const saved=h.snapshotLayout(true,false,1,r.tabs,r.activeTabs,[{id:"downloads",path:"/fixture/home/Downloads"}]);
 assert.equal(saved.places[0][0],"downloads");
 assert.equal(saved.places[1][0],null);
 assert(!JSON.stringify(saved).includes("/fixture"));
 assert.equal(await h.lookupStartupArchive(async()=>null,10),null);
 let complete;
 const late=new Promise(r=>complete=r);
 await assert.rejects(h.lookupStartupArchive(()=>late,5),/timed out/);
 complete("late.zip");
 console.log("PASS startup preference, aliases, path privacy, timeout");
})().catch(err=>{console.error(err);process.exitCode=1;});
