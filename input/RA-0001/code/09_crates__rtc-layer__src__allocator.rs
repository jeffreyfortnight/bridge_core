
}
];

/* ---------- code viewer ---------- */
let curFile = 0;
const tabsEl = document.getElementById('tabs');
const codeEl = document.getElementById('codeView');
function showFile(i){
  curFile = i;
  const f = FILES[i];
  codeEl.textContent = f.code;
  document.getElementById('fname').textContent = f.path + '   (' + f.code.split('\n').length + ' lines)';
  document.getElementById('fnote').innerHTML = '<b class="text-white">Примечание.</b> ' + f.note.replace(/&/g,'&amp;').replace(/</g,'&lt;');
  [...tabsEl.children].forEach((b,j)=>b.classList.toggle('on', j===i));
}
FILES.forEach((f,i)=>{
  const b = document.createElement('button');
  b.className = 'tabbtn'; b.textContent = f.name;
  b.onclick = ()=>showFile(i);
  tabsEl.appendChild(b);
});
showFile(0);
document.getElementById('copyBtn').onclick = async (e)=>{
  const t = FILES[curFile].code;
  try { await navigator.clipboard.writeText(t); }
  catch(_) { const ta=document.createElement('textarea'); ta.value=t; document.body.appendChild(ta); ta.select(); document.execCommand('copy'); ta.remove(); }
  e.target.textContent = 'Скопировано'; setTimeout(()=>e.target.textContent='Копировать',1200);
};
document.getElementById('dlBtn').onclick = ()=>{
  const f = FILES[curFile];
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([f.code],{type:'text/plain'}));
  a.download = f.path.split('/').pop();
  a.click(); URL.revokeObjectURL(a.href);
};

/* ---------- calculator ---------- */
const $ = id => document.getElementById(id);
function calc(){
  const mb = +$('iBytes').value, rg = +$('iRanges').value, cost = +$('iCost').value,
        bw = +$('iBw').value, co = +$('iCo').value, waste = +$('iWaste').value;
  $('vBytes').textContent = mb + ' МБ';
  $('vRanges').textContent = rg.toLocaleString('ru-RU');
  $('vCost').textContent = cost.toFixed(1) + ' мкс';
  $('vBw').textContent = bw + ' ГБ/с';
  $('vCo').textContent = '×' + co;
  $('vWaste').textContent = waste + '%';
  const bytes = mb * 1e6 * (1 + waste/100);
  const ranges = rg / co;
  const tBytes = bytes / (bw * 1e9) * 1000;
  const tCmd = ranges * cost / 1000;
  const total = tBytes + tCmd;
  const cells = [
    ['Время байт', tBytes.toFixed(1) + ' мс', '#6cc4ff'],
    ['Время команд', tCmd.toFixed(1) + ' мс', tCmd > tBytes ? '#ff8a8a' : '#5ee08a'],
    ['Итого копирование', total.toFixed(1) + ' мс', '#fff'],
    ['Потолок fps от копирования', (1000/total).toFixed(0) + ' fps', '#f2b84b'],
  ];
  $('calcOut').innerHTML = cells.map(c=>