
/* Letterboxd: only which films were watched. u: the member name, f: films by title, did: titles already ticked once, sent: titles sent back */
const lb={u:'',f:{},did:{},sent:{},...Object.fromEntries(Object.entries(load('lb',{})).filter(([,v])=>v!=null))},keepLb=()=>save('lb',lb);
/* "F1" and "F1: The Movie" are the same film when the year is too */
const short=t=>norm(String(t).split(/[:–—(]| - /)[0]);
/* films Letterboxd writes differently: Extraction II, Philosopher's Stone, Fear Street: 1994, 3-D */
const lbKey=t=>norm(num1(String(t).replace(/philosopher.s stone/i,"Sorcerer's Stone").replace(/: part (one|two|three)( - |: )/i,': ').replace(/ (in )?3-?d$/i,'')));
const lbTm=new Map;for(const a of Object.values(lb.f))for(const e of a)if(e[3])lbTm.set(String(e[3]),e);
function lbHas(m){if(m.k!=='movie')return null;const near=(k,d)=>(lb.f[k]||[]).find(e=>!e[0]||!m.y||Math.abs(e[0]-m.y)<=d);return m.tm&&lbTm.get(String(m.tm))||near(norm(m.t),1)||near(lbKey(m.t),1)||(lb.f[short(m.t)]||[]).find(e=>e[0]&&e[0]===m.y)||(lb.f['~'+norm(m.t)]||[]).find(e=>e[0]===m.y)||null}
/* ticks a film once. If you take the tick away in Afterglow, it stays away */
function lbMark(m){if(!m||m.k!=='movie'||lb.did[m.id])return false;const e=lbHas(m);if(!e)return false;lb.did[m.id]=1;if(seen.has(m.id))return false;seen.add(m.id);const d=Date.parse(e[1]+'T12:00');if(d){when[m.id]=d/1e3|0;const s=spot(m);if(s&&(s.at||0)<d/1e3+129600)dropSpots(m)}return true}
function lbTake(list){let fresh=0;for(const x of list){const k=lb.f[norm(x.t)]?norm(x.t):lbKey(x.t);if(!k)continue;const a=lb.f[k]??=[],y=x.y||0,o=a.find(e=>e[0]===y);if(o){if(x.tm)o[3]=x.tm;/* seen once more since then */if(x.d>o[1]){o[1]=x.d;for(const m of Object.values(T))if(seen.has(m.id)&&lbHas(m)===o)when[m.id]=Math.max(when[m.id]||0,Date.parse(x.d+'T12:00')/1e3|0)}continue}const e=[y,x.d||'',x.t,x.tm||''],s=short(x.t);a.push(e);fresh++;if(e[3])lbTm.set(String(e[3]),e);if(s!==k)(lb.f['~'+s]??=[]).push(e)}
  let n=0;for(const m of Object.values(T))if(lbMark(m)){unlist([m.id]);if(m.own)n++}keepLb();save('seen',[...seen]);save('when',when);if(n||fresh)stale();return[fresh,n]}
const lbSay=([a,n])=>a?`${a} ${a===1?'movie':'movies'} from Letterboxd${n?`, ${n} on this PC ${n===1?'is':'are'} now ticked`:''}`:'Nothing new on Letterboxd';
async function lbFeed(quiet){try{const r=lbTake(await inv('lb_feed',{user:lb.u}));if(!quiet||r[0])toast(lbSay(r));if(!P.on&&!(quiet&&/INPUT|TEXTAREA/.test(document.activeElement.tagName)))keepY(redraw);return true}catch(e){if(!quiet)toast(String(e));return false}}
let lbDone=0,lbAsking=0;function lbAuto(){if(lb.u&&online&&!lbDone){lbDone=1;lbFeed(true)}}
const lbBack=()=>[...seen].map(i=>T[i]).filter(m=>m?.k==='movie'&&/^tt\d+$/.test(m.id)&&!lb.sent[m.id]&&!lbHas(m));
async function lbFile(got){try{const l=await got;if(l){toast(lbSay(lbTake(l)));keepY(redraw)}}catch(e){toast(String(e))}}
async function lbClick(k){if(k==='on'){const v=$('#lbu').value.trim();if(!v||lbAsking)return;const was=lb.u;lbAsking=1;lb.u=v.replace(/^@|^.*letterboxd\.com\/|\/.*$/g,'');toast('Asking Letterboxd…');if(await lbFeed(false))keepLb();else lb.u=was;lbAsking=0;keepY(redraw)}
  else if(k==='now')lbFeed(false);else if(k==='off'){lb.u='';keepLb();keepY(redraw);toast('Disconnected. Your ticks stay')}else if(k==='page')inv('open_link',{u:'https://letterboxd.com/settings/data/'});else if(k==='file')lbFile(inv('lb_file'));
  else if(k==='send'){const a=lbBack();if(!a.length)return;const q=s=>`"${String(s).replace(/"/g,'\\"')}"`;try{await inv('lb_send',{csv:'imdbID,Title,Year\n'+a.map(m=>`${m.id},${q(m.t)},${m.y||''}`).join('\n')+'\n'})}catch(e){return toast(String(e))}
    for(const m of a)lb.sent[m.id]=1;keepLb();keepY(redraw);toast('Drop “Watched in Afterglow” on the Letterboxd page','I didn\'t finish',()=>{for(const m of a)delete lb.sent[m.id];keepLb();keepY(redraw)})}}
const lbName=()=>lb.u?`<div class="seg"><b style="align-self:center;margin-right:10px">${esc(lb.u)}</b><button data-lb="now">Check now</button><button data-lb="off">Disconnect</button></div>`:'<div class="seg"><label class="find"><input id="lbu" placeholder="Your Letterboxd name" aria-label="Your Letterboxd name" autocomplete="off" spellcheck="false"></label><button data-lb="on">Connect</button></div>';
const lbStat=()=>{const n=Object.entries(lb.f).filter(([k])=>k[0]!=='~').reduce((a,[,v])=>a+v.length,0);return`<span>${n?`${n} watched ${n===1?'movie':'movies'}, ${DATA.filter(m=>m.own&&lbHas(m)).length} of them on this PC`:'Nothing from Letterboxd yet'}</span>`};
const lbSend=()=>{const n=lbBack().length;return n?`<div class="seg"><button data-lb="send">Send ${n} ${n===1?'movie':'movies'}</button></div>`:'<span style="color:var(--soft)">Nothing to send</span>'};
