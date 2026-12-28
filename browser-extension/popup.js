const status=document.getElementById('status'),button=document.getElementById('toggle');
let enabled=false;
function render(s){enabled=s.enabled;status.textContent=s.status;button.disabled=false;button.textContent=enabled?'Disable browser control':'Enable browser control';}
async function refresh(){try{render(await chrome.runtime.sendMessage({action:'state'}));}catch(e){status.textContent='Unavailable';}}
button.addEventListener('click',async()=>{button.disabled=true;render(await chrome.runtime.sendMessage({action:'toggle',enabled:!enabled}));});
refresh();