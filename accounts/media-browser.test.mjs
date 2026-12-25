import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {runInNewContext} from 'node:vm';
const context={Uint8Array};
runInNewContext(readFileSync(new URL('public/media-web.js',import.meta.url),'utf8'),context);
const {inspectJpeg,fit}=context.TaktMedia;
const fixture=Buffer.from('/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAoHBwgHBgoICAgLCgoLDhgQDg0NDh0VFhEYIx8lJCIfIiEmKzcvJik0KSEiMEExNDk7Pj4+JS5ESUM8SDc9Pjv/2wBDAQoLCw4NDhwQEBw7KCIoOzs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozs7Ozv/wAARCAAYACADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDzCCw6cVoQWHtWrBYe1aEFh04pQmY4THeZlQWHTitGCw9q1ILDpxWhBYe1dcJn1OEx3mU4LD2rRgsOnFFFeTBs/KsJVmaEFh7VoQWHTiiiuuDZ9ThKsz//2Q==','base64');
test('visual fit bounds and preserves orientation without upscaling',()=>{
  const check=(w,h,res)=>JSON.stringify(fit(w,h,res));
  assert.equal(check(3840,2160,540),'{"width":960,"height":540}');
  assert.equal(check(1080,1920,540),'{"width":540,"height":960}');
  assert.equal(check(640,480,360),'{"width":480,"height":360}');
  assert.equal(check(32,24,540),'{"width":32,"height":24}');
  assert.equal(fit(0,10,540),null);
});
test('bounded actual baseline JPEG and removal of EXIF/comment metadata',()=>{
  const good=inspectJpeg(fixture);
  assert.ok(good);assert.equal(good.width,32);assert.equal(good.height,24);
  const metadata=Buffer.from([255,225,0,5,65,66,67,255,254,0,5,68,69,70]);
  const dirty=Buffer.concat([fixture.subarray(0,2),metadata,fixture.subarray(2)]);
  assert.equal(inspectJpeg(dirty),null);
  const clean=inspectJpeg(dirty,true);
  assert.ok(clean);
  assert.deepEqual(Buffer.from(clean.bytes),fixture);
  const huge=Buffer.from(fixture);const sof=huge.indexOf(Buffer.from([255,192]));
  assert.ok(sof>=0);
  huge.writeUInt16BE(3000,sof+7);
  assert.equal(inspectJpeg(huge,true),null);
  const progressive=Buffer.from(fixture);progressive[sof+1]=194;
  assert.equal(inspectJpeg(progressive,true),null);
  assert.equal(inspectJpeg(fixture.subarray(0,fixture.length-2)),null);
  const hidden=Buffer.concat([fixture.subarray(0,-2),Buffer.from([255,225,0,4,1,2,255,217])]);
  assert.equal(inspectJpeg(hidden,true),null);
});

test('720p screen profile is bounded and legacy/motion still reject enhanced dimensions',()=>{
  const check=(w,h,res,profile)=>JSON.stringify(fit(w,h,res,profile));
  assert.equal(check(3840,2160,720,'screen'),'{"width":1280,"height":720}');
  assert.equal(check(1080,1920,720,'screen'),'{"width":720,"height":1280}');
  assert.equal(check(3840,2160,720,'motion'),'{"width":960,"height":540}');
  assert.equal(check(3840,2160,720,'legacy'),'{"width":960,"height":540}');
  const header=Buffer.from(fixture),sof=header.indexOf(Buffer.from([255,192]));
  header.writeUInt16BE(720,sof+5);header.writeUInt16BE(1280,sof+7);
  assert.equal(inspectJpeg(header,false,'legacy'),null);
  assert.equal(inspectJpeg(header,false,'motion'),null);
  assert.deepEqual([inspectJpeg(header,false,'screen').width,inspectJpeg(header,false,'screen').height],[1280,720]);
});
test('desktop events are exact atomic inputs; one scalar, no clipboard or held state',()=>{
  const valid=context.TaktMedia.desktopEventValid;
  for(const event of [
    {type:'move',x:0,y:65535},{type:'click',x:100,y:200,button:'right'},{type:'scroll',x:1,y:2,delta:-3},
    {type:'text',text:'Ж'},{type:'text',text:'😀'},{type:'text',text:' '},{type:'key',key:'ArrowRight'}
  ])assert.ok(valid(event));
  for(const event of [
    {type:'move',x:-1,y:0},{type:'move',x:1,y:65536},{type:'click',x:1,y:1,button:'middle'},
    {type:'scroll',x:1,y:2,delta:0},{type:'scroll',x:1,y:2,delta:4},{type:'text',text:'ab'},{type:'text',text:'a\n'},
    {type:'text',text:'\u200f'},{type:'text',text:'\ud800'},{type:'key',key:'F4'},{type:'key',key:'Control'},
    {type:'key',key:'Tab',ctrl:true},{type:'clipboard',text:'secret'},{type:'pointerDown',x:1,y:1}
  ])assert.equal(valid(event),false);
});