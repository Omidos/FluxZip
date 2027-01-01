const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const vm = require('node:vm');
const ts = require('typescript');
const {join}=require('node:path');
// Public package identity is a compatibility contract, separate from branding.
const config=JSON.parse(readFileSync(join(__dirname,'../src-tauri/tauri.conf.json'),'utf8'));
const pkg=JSON.parse(readFileSync(join(__dirname,'../package.json'),'utf8'));
assert.equal(config.productName,'FluxZip');
assert.equal(config.identifier,'com.omidos.fluxzip');
assert.equal(config.bundle.windows.nsis.installMode,'currentUser');
assert.equal(config.version,pkg.version);
const source = ts.transpileModule(readFileSync(require('node:path').join(__dirname,'../src/update.ts'),'utf8').replace('import { isTauri } from "./api";', 'const isTauri=()=>false;'),{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}}).outputText;
const cache=new Map();let fixtures=[],requests=0;
const context={exports:{},Date,fetch:async()=>{requests++;return {ok:true,json:async()=>fixtures}},localStorage:{getItem:k=>cache.get(k)??null,setItem:(k,v)=>cache.set(k,v)}};
vm.runInNewContext(source,context);const {compareVersions,checkForUpdates,extractSha256}=context.exports;
const asset=(name)=>({name,browser_download_url:`https://github.com/Omidos/FluxZip/releases/download/v1.0.1/${name}`,size:1024,digest:`sha256:${'a'.repeat(64)}`});
const release=(tag,assets,draft=false)=>({tag_name:tag,name:tag,html_url:`https://github.com/Omidos/FluxZip/releases/tag/${tag}`,prerelease:tag.includes('-'),draft,assets});
(async()=>{
assert.ok(compareVersions('v1.0.0','v1.0.0-beta.1')>0);
assert.ok(compareVersions('1.0.0-beta.10','1.0.0-beta.2')>0);
assert.ok(compareVersions('1.0.0-rc.1','1.0.0-beta.10')>0);
assert.equal(compareVersions('1.0.0+build.2','1.0.0+build.1'),0);
assert.equal(compareVersions('1.0.0garbage','0.9.9'),0);
assert.equal(compareVersions('1.0.0-01','0.9.9'),0);
// Published artifact names: raw names below are CLI-only, not desktop packages.
const cliNames=['fluxzip-linux-x64','fluxzip-windows-x64.exe','fluxzip-macos-universal'];
const portable=asset('fluxzip-1.0.2-linux-x64-portable.tar.gz');
const deb=asset('FluxZip_1.0.2_amd64.deb');
const installer=asset('FluxZip_1.0.1_x64-setup.exe');
const dmg=asset('FluxZip_1.0.1_universal.dmg');
fixtures=[release('v2.0.0garbage',[installer]),release('v1.0.5',[installer],true),release('v1.0.4',cliNames.map(asset)),release('v1.0.3',[asset('FluxZip_1.0.3_amd64.deb')]),release('v1.0.2',[deb,portable]),release('v1.0.1',[installer,dmg,asset('SHA256SUMS.txt')])];
let r=await checkForUpdates('1.0.0','windows',true);assert.equal(r.update.tag,'v1.0.1');assert.equal(r.update.asset.name,installer.name);assert.equal(r.update.sha256,'a'.repeat(64));
// Older v3 cache may have advertised the CLI; it must not survive the fix.
cache.set('fluxzip-update-check-v3:linux',JSON.stringify({checkedAt:Date.now(),currentVersion:'1.0.0',update:{tag:'v9.9.9',asset:asset(cliNames[0])}}));
r=await checkForUpdates('1.0.0','linux');assert.equal(r.update.tag,'v1.0.2');assert.equal(r.update.asset.name,portable.name);assert.equal(requests,2);
await checkForUpdates('1.0.0','linux');assert.equal(requests,2);
r=await checkForUpdates('1.0.0','macos',true);assert.equal(r.update.tag,'v1.0.1');assert.equal(r.update.asset.name,dmg.name);
// No package at all: release page only, never a bare CLI or wrong platform asset.
fixtures=[release('v1.0.4',cliNames.map(asset))];for(const os of ['windows','linux','macos']){r=await checkForUpdates('1.0.0',os,true);assert.equal(r.update.tag,'v1.0.4');assert.equal(r.update.asset,null);assert.equal(r.update.sha256,null);}
// Debian-only releases remain discoverable as a manual system-package fallback.
fixtures=[release('v1.0.3',[asset('FluxZip_1.0.3_amd64.deb'),asset(cliNames[0])])];r=await checkForUpdates('1.0.0','linux',true);assert.equal(r.update.asset.name,'FluxZip_1.0.3_amd64.deb');
// A portable build older than the installed version is not a candidate.
fixtures=[release('v1.0.3',[asset('FluxZip_1.0.3_amd64.deb')]),release('v0.9.9',[asset('fluxzip-0.9.9-linux-x64-portable.tar.gz')])];r=await checkForUpdates('1.0.0','linux',true);assert.equal(r.update.tag,'v1.0.3');
fixtures=[release('v1.0.0',[asset('FluxZip_1.0.0_x64-setup.exe')])];r=await checkForUpdates('1.0.0-beta.1','windows',true);assert.equal(r.update.tag,'v1.0.0');
assert.equal(extractSha256('sha512:abcd'),null);
console.log('PASS updater version precedence, valid tags, actual desktop packages vs CLI, portable priority, stale cache exclusion, draft exclusion, SHA and release fallback');
})().catch(err=>{console.error(err);process.exitCode=1;});
