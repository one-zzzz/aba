function updShow(u){
  const e=document.createElement('section');e.id='upd';e.setAttribute('role','dialog');e.setAttribute('aria-modal','true');e.setAttribute('aria-labelledby','updh');e.dataset.tauriDragRegion='';
  e.innerHTML=`<div class="uin"><div class="mark">${$('header .mark').innerHTML}</div><h1 id="updh">New update</h1><p>Afterglow ${esc(u.v)} is ready. You have ${esc(u.now)}.</p>${u.notes.length?`<ul>${u.notes.map(n=>`<li>${esc(n)}</li>`).join('')}</ul>`:''}<div class="ub"><button class="btn main" data-up="now">Update now</button><button class="btn" data-up="next">Remind me next time</button><button class="btn" data-up="later">Don't remind me for 15 days</button></div><div class="ug" hidden><i></i></div><small role="status"></small></div>`;
  const was=document.activeElement,say=t=>$('small',e).textContent=t,shut=()=>{delete R.dataset.upd;e.classList.add('go');setTimeout(()=>e.remove(),200);was?.focus?.({preventScroll:true})};let busy=0;
  hear('update',n=>{$('.ug i',e).style.width=n+'%';say(n<100?`Downloading, ${n}%`:'Restarting…')});
  e.onclick=async x=>{x.stopPropagation();const k=x.target.closest('button')?.dataset.up;if(!k||busy)return;if(k==='next')return shut();if(k==='later'){save('updq',Date.now()+15*864e5);return shut()}
    busy=1;$$('button',e).forEach(b=>b.disabled=true);$('.ug',e).hidden=false;say('Downloading…');
    try{await inv('update_now')}catch(q){busy=0;$$('button',e).forEach(b=>b.disabled=false);$('.ug',e).hidden=true;say(String(q).replace(/\.?$/,'.')+' You can also get it from the GitHub page.')}};
  e.addEventListener('keydown',x=>{x.stopPropagation();const b=$$('button:not([disabled])',e),i=b.indexOf(document.activeElement);if(x.key==='Escape'&&!busy)shut();else if((x.key==='Tab'||x.key.startsWith('Arrow'))&&b.length){x.preventDefault();const back=x.shiftKey||x.key==='ArrowLeft'||x.key==='ArrowUp';b[(i+(back?-1:1)+b.length)%b.length].focus()}});
  $('#pop').hidden=true;$('#menu').hidden=true;R.dataset.upd=1;document.body.append(e);$('button',e).focus({preventScroll:true})}
async function updLook(){if(load('updq',0)>Date.now())return;const u=await inv('update_check').catch(()=>null);if(!u)return;const show=()=>P.on||document.hidden?setTimeout(show,3000):updShow(u);show()}
{const go=()=>R.dataset.ready?setTimeout(updLook,700):setTimeout(go,300);go()}
