const FX={sel:'miss',pick:new Set,pics:1,info:1,copied:new Set,got:null,off:new Set,busy:'',files:[],done:[]},FXN=10;
const fixLack=m=>[m.art?.np||!m.art?.poster?'poster':'',m.plain||!m.art?.bg?'banner':'',m.d?'':'plot',m.k==='movie'&&m.pp&&!m.dir?.length?'directors':'',m.pp&&!m.cast?.length?'actors':'',m.g.length?'':'genres'].filter(Boolean);
const fixAll=()=>DATA.filter(m=>m.own&&/^tt\d+$/.test(m.id)).sort((a,b)=>nm(a).localeCompare(nm(b)));
const fixLacks=()=>fixAll().filter(m=>fixLack(m).length);
const fixWho=()=>FX.sel==='all'?fixAll():FX.sel==='pick'?fixAll().filter(m=>FX.pick.has(m.id)):fixLacks();
const fixRows=()=>[...FX.sel==='pick'?[]:FX.files.map(f=>({id:f.id,kind:f.show?'show':'movie',...(f.min?{minutes:f.min}:{}),file:f.p.split('\\').pop(),need:['imdb_id','title','year',...(FX.pics?['poster','banner','logo']:[]),...(FX.info?['plot','directors','actors','countries','genres']:[])]})),
  ...fixWho().map(m=>{const lack=fixLack(m),f=m.files?.[0]||eps(m)[0]?.f;return{id:m.id,title:m.t,year:m.y||undefined,kind:m.k,minutes:m.k==='movie'&&m.m||undefined,episodes:m.k==='show'?eps(m).length:undefined,file:f?.p.split('\\').pop(),quality:f?.q||undefined,missing:lack.length?lack:undefined}})];
const fixParts=()=>{const a=fixRows(),o=[];for(let i=0;i<a.length;i+=FXN)o.push(a.slice(i,i+FXN));return o};
function fixAsk(rows,n,of){const P=FX.pics,F=FX.info,file=rows.some(r=>r.id.startsWith('file-'));return`I use ABA, a Windows app for the movies and shows on my own PC. ${P&&F?'Please find real posters, banners and facts for the titles below':P?'Please find real posters and banners for the titles below':'Please find the facts for the titles below'}. Search the web for every one of them, and don't answer from memory.

TITLES${of>1?` (part ${n} of ${of})`:''}
${rows.map(r=>JSON.stringify(r)).join('\n')}

"file" is the name of the video file and "minutes" is its real length. Use them with the year to be sure it's the right title and not another one with the same name. "missing" says what ABA has nothing for, so look hardest for that.
${file?'For a title whose id starts with "file-", find out which one it is and put its IMDb number in "imdb_id".\n':''}
WHAT TO FIND
${P?`- "poster": the official poster, upright, 2 wide and 3 high. At least 1000 x 1500 pixels, better 2000 x 3000.
- "banner": an official wide picture of it (a backdrop or a still), 16 wide and 9 high. At least 1920 x 1080 pixels, better 3840 x 2160. It must have no title, text or logo in it. ABA writes the title and the description and puts the buttons over the LEFT side, so the left 45% has to be calm: sky, a wall, darkness or blur. Faces and everything important have to be in the right half, and not in the top 10%.
- "logo": the official title lettering as a PNG with a see-through background, at least 800 pixels wide. Leave it out if there is none.
`:''}${F?`- "plot": two plain sentences in English without spoilers.
- "directors", "actors" (the main ones first, up to 6), "countries", "genres" (up to 3), "year".
`:''}
${P?`RULES FOR THE PICTURES
- Only real, official pictures that were made for that movie or show. Never make, draw, change, extend or enlarge a picture with AI, and never use AI pictures or fan art from others.
- No watermarks, website names, frames or collages. Posters in English, or without text.
- Sharp, and not enlarged from a smaller one. JPG or PNG.
- Right for the whole family.
- Look here first: themoviedb.org, fanart.tv, thetvdb.com, impawards.com and the studio's own pages.
- Open every picture once, to be sure that the address works and that its size and shape are right.
`:''}${F?'Check the facts on imdb.com, themoviedb.org or wikipedia.org.\n':''}If you can't find something good, leave it out. Don't guess, and never invent an address.

YOUR ANSWER
${P?`1. If you can make files and download pictures: one file called aba.zip with aba.json and the pictures in it. Name them like ${rows.find(r=>r.id.startsWith('tt'))?.id||'tt0133093'}-poster.jpg, -banner.jpg and -logo.png, and write those names in aba.json.
2. If you can't download pictures: only aba.json, with the direct https address of every picture. It has to end at the picture itself, not at a page that shows it.
3. If you can't make files: the same JSON in one code block.
`:'One file called aba.json. If you can\'t make files, write the same JSON in one code block.\n'}
aba.json looks like this, and nothing else may be in it:
{"aba":1,"titles":[{"id":"${rows[0]?.id||'tt0133093'}"${file?',"imdb_id":"tt0133093"':''}${P?',"poster":"…","banner":"…","logo":"…"':''}${F?',"plot":"…","directors":["…"],"actors":["…"],"countries":["…"],"genres":["…"],"year":1999':''}}]}
Keep every "id" exactly as it is above.`}
const fixNames={dir:'Director',cast:'Actors',y:'Year',ct:'Country',g:'Kind',d:'Description'},fixVal=v=>Array.isArray(v)?v.join(', '):v==null||v===''?'':String(v);
const fixOk=x=>Object.keys(x.set).length||Object.values(x.pics).some(p=>p.w);
function fixCard(x){const P=x.pics,on=fixOk(x)&&!FX.off.has(x.id),old=T[x.id],u=k=>`${ART}fixnew/${x.id}-${k}.jpg?v=${FX.at}`;return`<section class="fxc${on?'':' off'}" data-fxc="${esc(x.id)}"><button class="fxt" role="checkbox" aria-checked="${on}" data-fxon ${fixOk(x)?'':'disabled'} aria-label="Use this: ${esc(x.t)}"><span class="box0">${ic('check')}</span></button>
  <div class="fxp">${P.poster?.w?`<img src="${u('poster')}" alt="New poster">`:old&&!old.art?.np?`<img class="was" src="${art(old,'poster')}" alt="Your poster now">`:'<span></span>'}<small>${P.poster?.w?'New poster':'As it is'}</small></div>
  <div class="fxb">${P.banner?.w?`<div><img src="${u('banner')}" alt="New banner"><i></i>${P.logo?.w?`<img class="lg" src="${ART}fixnew/${x.id}-logo.png?v=${FX.at}" alt="">`:old?.logo?`<img class="lg" src="${art(old,'logo')}" alt="">`:`<b>${esc(x.t)}</b>`}</div><small>New banner, ${P.banner.w} × ${P.banner.h}</small>`:`<div>${old?`<img class="was" src="${art(old,'card')}" alt="Your banner now">`:''}</div><small>As it is</small>`}</div>
  <div class="fxi"><h3>${esc(x.t)}${x.y?`<small>${esc(x.y)}</small>`:''}</h3>${x.file?`<p class="ok">${ic('check')}Found out what ${esc(x.file.split('\\').pop())} is</p>`:''}${Object.keys(fixNames).filter(k=>k in x.set).map(k=>`<p><b>${fixNames[k]}</b>${esc(fixVal(x.set[k]))}</p>`).join('')}${['poster','banner','logo'].filter(k=>P[k]?.bad).map(k=>`<p class="no">The ${k==='logo'?'title art':k} can't be used: ${esc(P[k].bad)}.</p>`).join('')}${P.banner?.say?`<p class="no">${esc(P.banner.say)}</p>`:''}${fixOk(x)?'':'<p class="no">Nothing new here.</p>'}</div></section>`}
function fixPage(){const lacks=fixLacks(),all=fixAll(),parts=fixParts(),g=FX.got,n=g?g.got.filter(x=>fixOk(x)&&!FX.off.has(x.id)).length:0,seg=(k,a)=>`<div class="seg" role="group">${a.map(([v,t])=>`<button data-fx="${k}" data-v="${v}" aria-pressed="${String(FX[k])===String(v)}">${t}</button>`).join('')}</div>`;
  if(g)return`<div class="page fix"><div class="head"><h1>Look at it first</h1><div class="tools"><button class="btn sm" data-fx="drop">Throw it away</button><button class="btn sm main" data-fx="use" ${n?'':'disabled'}>Use ${n===1?'1 title':n+' titles'}</button></div></div><p class="quiet">Nothing has changed yet. Untick what you don't want.${g.lost?` ${g.lost} ${g.lost===1?'title in the file is':'titles in the file are'} not in your library.`:''}</p><div class="fxl">${g.got.map(fixCard).join('')}</div></div>`;
  return`<div class="page fix"><div class="head"><h1>Posters and info with AI</h1></div><p class="quiet">For when ABA has no poster, a wrong banner or missing facts. Any AI that can search the web finds the real ones, and ABA checks them before anything changes.</p>
  <ol class="fxs"><li><h2>Choose what to ask for</h2><div>${seg('sel',[['miss',`What is missing something<small>${lacks.length+FX.files.length}</small>`],['all',`Everything<small>${all.length+FX.files.length}</small>`],['pick',`Let me pick<small>${FX.pick.size}</small>`]])}${FX.sel==='pick'?`<label class="find fxf"><input id="fxq" placeholder="Find a title" autocomplete="off" spellcheck="false" aria-label="Find a title"></label><div class="fxg">${all.map(m=>`<button data-fxp="${m.id}" aria-pressed="${FX.pick.has(m.id)}"><img class="bk" loading="lazy" src="${art(m,'poster')}" alt=""><span>${esc(m.t)}</span></button>`).join('')}</div>`:''}<div class="fxw">${[['pics','Posters and banners'],['info','Director, actors and facts']].map(([k,t])=>`<button data-fx="${k}" role="checkbox" aria-checked="${!!FX[k]}"><span class="box0">${ic('check')}</span>${t}</button>`).join('')}</div></div></li>
  <li><h2>Copy the question</h2><div>${parts.length&&(FX.pics||FX.info)?`<p>Paste it into Claude, ChatGPT, Gemini or any other AI that can search the web. ${parts.length>1?`AIs do better with a few titles at a time, so there are ${parts.length} parts. Paste each one into a new chat.`:''} Only names, years, lengths and file names are in it.</p><div class="seg">${parts.map((p,i)=>`<button data-fxc1="${i}" class="${FX.copied.has(i)?'did':''}">${ic(FX.copied.has(i)?'check':'copy')}${parts.length>1?`Part ${i+1}`:'Copy the question'}</button>`).join('')}<button data-fx="see">Read it first</button></div><pre id="fxsee" hidden></pre>`:`<p>${FX.pics||FX.info?FX.sel==='pick'?'Pick at least one title above.':'Nothing is missing. Choose “Everything” or pick titles to get other pictures.':'Choose pictures, facts or both above.'}</p>`}</div></li>
  <li><h2>Give ABA the answer</h2><div>${FX.busy?`<p class="stat">${esc(FX.busy)}</p>`:`<p>Drop the file here, or paste what the AI wrote. ABA keeps its own copy of everything, so you can delete the file afterwards.</p><div class="seg"><button data-fx="file">Choose the file</button><button data-fx="paste">Paste the answer</button></div>`}</div></li></ol>
  ${FX.done.length?`<div class="fxd"><h2>Changed with AI</h2><div class="seg">${FX.done.map(i=>T[i]).filter(Boolean).map(m=>`<button data-fxu="${m.id}" title="Go back to how it was">${esc(m.t)}${ic('again')}</button>`).join('')}</div><p>Press one to go back to how it was before.</p></div>`:''}</div>`}
PAGES.fix=()=>{fixLoad();return fixPage()};
let fixT=0;const fixLoad=()=>{if(Date.now()-fixT<1500)return;fixT=Date.now();Promise.all([inv('fix_files'),inv('fix_list')]).then(([f,d])=>{if(JSON.stringify([f,d])===JSON.stringify([FX.files,FX.done]))return;FX.files=f;FX.done=d;fixDraw()}).catch(()=>{})};
const fixDraw=()=>{const w=views.get('fix');if(w)w.stale=1;if(cur.p==='fix'&&!P.on)keepY(redraw)};
hear('fix',([a,b])=>{FX.busy=`Checking ${a} of ${b}`;const e=$('.fix .stat',now?.el);if(e)e.textContent=FX.busy});
async function fixTake(job){if(FX.busy)return;FX.busy='Reading the file';fixDraw();try{const r=await job();FX.busy='';if(r){FX.got=r;FX.at=Date.now();FX.off=new Set;if(!r.got.length){FX.got=null;toast('None of those titles are in your library')}}}catch(e){FX.busy='';toast(String(e))}if(FX.got&&cur.p!=='fix')go({p:'fix'});fixDraw();if(FX.got)scrollTo({top:0,behavior:'instant'})}
const fixDrop=f=>f.size>9e8?toast('That file is too big'):fixTake(async()=>window.__TAURI__.core.invoke('fix_drop',new Uint8Array(await f.arrayBuffer())));
const fixIs=async f=>/\.zip$/i.test(f.name)?cur.p==='fix'||/^aba/i.test(f.name):/\.(json|txt|md)$/i.test(f.name)&&f.size<4e6&&(cur.p==='fix'||/"aba"\s*:\s*1\b[\s\S]*"titles"/.test(await f.text()));
async function fixUse(){const a=FX.got.got.filter(x=>fixOk(x)&&!FX.off.has(x.id));FX.got=null;FX.busy='Putting them in place';fixDraw();let bad=0;for(const x of a)if(x.file)await inv('identify',{path:x.file,id:x.id}).then(t=>{if(t)upsert(t)}).catch(()=>bad++);const ids=a.map(x=>x.id),n=await inv('fix_use',{ids}).catch(()=>0);inv('look').then(takeLook).catch(()=>{});FX.busy='';FX.copied=new Set;fixT=0;fixLoad();stale();fixDraw();toast(`${n===1?'1 title':n+' titles'} changed${bad?`, ${bad} could not be named`:''}`,'Undo',()=>fixBack(ids))}
const fixBack=ids=>inv('fix_undo',{ids}).then(n=>{fixT=0;fixLoad();stale();fixDraw();toast(n===1?`${T[ids[0]]?.t} is how it was before`:`${n} titles are how they were before`)}).catch(e=>toast(String(e)));
function fixPaste(b){menu(b,`<p>Paste what the AI wrote</p><div class="fxa"><textarea rows="7" spellcheck="false" aria-label="The answer" placeholder="The whole code block"></textarea><button data-v="1">Read it</button></div>`,x=>{const t=$('#menu textarea').value;if(!x?.dataset.v||!t.trim())return;$('#menu').hidden=true;fixTake(()=>inv('fix_text',{text:t}))},460);$('#menu textarea').focus({preventScroll:true})}
function fixClick(d,b){if(d.fxp){FX.pick.has(d.fxp)?FX.pick.delete(d.fxp):FX.pick.add(d.fxp);FX.copied=new Set;const q=$('#fxq')?.value,y=$('.fxg',now.el).scrollTop;keepY(redraw);$('.fxg',now.el).scrollTop=y;if(q){$('#fxq').value=q;fixFind(q)}}
  else if(d.fxc1!=null){const a=fixParts(),i=+d.fxc1;inv('fix_copy',{text:fixAsk(a[i],i+1,a.length)}).then(()=>{FX.copied.add(i);keepY(redraw);toast('Copied. Paste it into your AI')})}
  else if(d.fxu)fixBack([d.fxu]);else if('fxon'in d){const i=b.closest('[data-fxc]').dataset.fxc;FX.off.has(i)?FX.off.delete(i):FX.off.add(i);keepY(redraw)}
  else if(d.fx==='sel'){FX.sel=d.v;FX.copied=new Set;keepY(redraw)}else if(d.fx==='pics'||d.fx==='info'){FX[d.fx]=FX[d.fx]?0:1;FX.copied=new Set;keepY(redraw)}
  else if(d.fx==='see'){const e=$('#fxsee'),a=fixParts();e.hidden=!e.hidden;e.textContent=fixAsk(a[0],1,a.length);b.textContent=e.hidden?'Read it first':'Hide it'}
  else if(d.fx==='file')fixTake(()=>inv('fix_file'));else if(d.fx==='paste')fixPaste(b);else if(d.fx==='drop'){FX.got=null;keepY(redraw)}else if(d.fx==='use')fixUse();else return 0;return 1}
function fixFind(q){const Q=wordsOf(q);for(const e of $$('.fxg button',now.el)){const W=wordsOf(e.textContent);e.hidden=!Q.every(w=>W.some(x=>x.startsWith(w)))}}
addEventListener('input',e=>{if(e.target.id==='fxq')fixFind(e.target.value)});
const fixOne=id=>{FX.sel='pick';FX.pick=new Set([id]);FX.copied=new Set;FX.got=null;const w=views.get('fix');if(w)w.stale=1;go({p:'fix'})};
