import assert from "node:assert/strict";
import {mkdtempSync,rmSync} from "node:fs";
import {dirname,join} from "node:path";
import {fileURLToPath,pathToFileURL} from "node:url";
import {buildSync} from "esbuild";
const dir=dirname(fileURLToPath(import.meta.url));
const temp=mkdtempSync(join(dir,".recipe-test-"));
try {
  const outfile=join(temp,"bundle.mjs");
  buildSync({stdin:{contents:`export * from '../src/compressionRecipes';export * from '../src/compressDraft';`,resolveDir:dir},bundle:true,format:"esm",platform:"node",outfile});
  const {parseRecipes,encodeRecipes,validRecipe,recipeFromDraft,applyRecipe,draftIssue,compatibleRecipe,compressionBlockSize,recipeKey,MAX_RECIPES,newCompressDraft}=await import(pathToFileURL(outfile));
  const MiB=1024*1024;
  const source={...newCompressDraft(),profile:"smallest_7z",level:8,threads:4,volumeSize:100*MiB,password:"SYNTHETIC_SECRET",destination:"tree/SYNTHETIC_DEST",outputPath:"/fixture/SYNTHETIC_PATH.7z",overwrite:"overwrite"};
  const recipe=recipeFromDraft(source,false,8);assert.ok(recipe);
  assert.deepEqual(recipe,{profile:"smallest_7z",level:8,threads:4,blockSize:2*MiB,volumeSize:100*MiB,requirePassword:true,encryptHeaders:true});
  const stored=encodeRecipes([recipe]);assert.deepEqual(parseRecipes(stored),[recipe]);
  assert.doesNotMatch(stored,/SYNTHETIC|"password"|"outputPath"|"overwrite"|"destination"/i);
  const current={...newCompressDraft(),outputPath:"/fixture/current.zip",destination:"/fixture/chosen",overwrite:"overwrite"};
  const loaded=applyRecipe(current,recipe);assert.equal(current.profile,"fast_zip");
  assert.equal(loaded.outputPath,"/fixture/current.7z");assert.equal(loaded.destination,current.destination);
  assert.equal(loaded.overwrite,"error");assert.equal(loaded.password,"");assert.equal(loaded.requirePassword,true);assert.equal(loaded.showAdvanced,true);
  assert.equal(draftIssue(loaded,false,8,true),"password");assert.equal(draftIssue({...loaded,password:"  "},false,8,true),"password");
  assert.equal(draftIssue({...loaded,password:"new-fixture-pass"},false,8,true),null);
  assert.equal(compatibleRecipe(recipe,true,8),"mobile_split");assert.equal(compatibleRecipe(recipe,false,2),"threads");
  const hiddenBlock={...newCompressDraft(),profile:"smallest_7z",blockSize:8*MiB};
  const seven=recipeFromDraft(hiddenBlock,false,8);assert.ok(seven);
  assert.equal(compressionBlockSize(hiddenBlock),2*MiB);assert.equal(seven.blockSize,2*MiB);
  assert.equal(compressionBlockSize(applyRecipe(newCompressDraft(),seven)),seven.blockSize);
  assert.equal(validRecipe({...seven,blockSize:8*MiB}),false);
  const plain=recipeFromDraft(newCompressDraft(),false,8);assert.ok(plain);
  const stillEncrypted=applyRecipe({...loaded,password:"CURRENT_PASSWORD"},plain);
  assert.equal(stillEncrypted.requirePassword,true);assert.equal(stillEncrypted.password,"CURRENT_PASSWORD");
  const tar=recipeFromDraft({...newCompressDraft(),profile:"ultra_fast_zst"},false,8);assert.ok(tar);
  for(const change of [{password:"x"},{password:"  "},{requirePassword:true},{volumeSize:100*MiB}]){
    const draft={...newCompressDraft(),profile:"ultra_fast_zst",...change};assert.equal(draftIssue(draft,false,8,true),"tar_options");assert.equal(recipeFromDraft(draft,false,8),null);
  }
  assert.equal(draftIssue(applyRecipe(stillEncrypted,tar),false,8,true),"tar_options");
  assert.equal(draftIssue({...newCompressDraft(),password:"   "},false,8,true),"password");
  assert.equal(draftIssue({...newCompressDraft(),volumeSize:100*MiB},true,8,true),"mobile_split");
  assert.equal(draftIssue({...newCompressDraft(),threads:16},false,4,true),"threads");
  for(const bad of [{...recipe,password:"raw"},{...recipe,outputPath:"/evil"},{...recipe,level:10},{...recipe,threads:99999},{...recipe,blockSize:2},{...recipe,volumeSize:-1},{...recipe,requirePassword:"true"},{...recipe,requirePassword:false},{...recipe,profile:"ultra_fast_zst"},{...recipe,profile:"__proto__"},{...recipe,profile:"fast_zip"},null,"bad",{}]){
    assert.equal(validRecipe(bad),false);assert.deepEqual(parseRecipes(JSON.stringify([bad])),[]);assert.throws(()=>encodeRecipes([bad]));
  }
  assert.deepEqual(parseRecipes("{"),[]);assert.deepEqual(parseRecipes(" ".repeat(4097)),[]);
  assert.deepEqual(parseRecipes(JSON.stringify([plain,plain])),[]);assert.throws(()=>encodeRecipes([plain,plain]));
  const six=Array.from({length:MAX_RECIPES},(_,level)=>({...plain,level}));assert.equal(parseRecipes(encodeRecipes(six)).length,MAX_RECIPES);assert.throws(()=>encodeRecipes([...six,{...plain,level:9}]));
  assert.equal(recipeKey(plain),recipeKey({...plain}));assert.notEqual(recipeKey(plain),recipeKey(recipe));
  console.log("PASS compression recipes: exact bounded storage/no secrets or paths, required encryption and fresh password, device/format incompatibility, no-clobber review, invalid/oversize/duplicate rejection.");
} finally {rmSync(temp,{recursive:true,force:true});}
