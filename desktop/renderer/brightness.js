import brightness from '../src/brightness.cjs';

export function setupBrightness(redrawEffect) {
  const get = id => document.getElementById(id);
  const select = get('brightness-curve');
  const slider = get('led-bright');
  const chart = get('curve-chart').getContext('2d');
  const sweep = get('curve-sweep');
  const fields = get('curve-points');
  const factory = {name:'factory'};
  let customPoints = null;
  let previous = factory;
  let previewStep = 0;
  let timer;
  let gain = 1;
  const inputs = [];

  for (const [name,preset] of Object.entries(brightness.presets)) {
    select.add(new Option(preset.label,name));
  }
  function value() {
    return select.value === 'custom' ? {name:'custom',points:[...customPoints]} : {name:select.value};
  }
  function render() {
    const curve = value();
    const step = previewStep || Number(slider.value);
    const levels = [0,...[1,2,3,4,5].map(i => brightness.driveAt(curve,i))];
    gain = brightness.screenGain(levels[step]);
    const percent = (levels[step]*100).toFixed(1);
    get('curve-level').textContent = (previewStep ? 'Preview' : 'Slider')+' '+step*20+'% · '+percent+'% LED drive';
    fields.hidden = curve.name !== 'custom';
    if (!fields.hidden) inputs.forEach(({input,output},i) => {
      input.value = customPoints[i];
      output.value = (customPoints[i]/10)+'%';
      input.setAttribute('aria-valuetext',output.value+' drive');
    });
    const x = i => 50+i*80;
    const y = fraction => 85-fraction*71;
    chart.clearRect(0,0,480,112);
    chart.font = '12px sans-serif';
    chart.fillStyle = '#c4c8ce';
    chart.fillText('100%',3,18);
    chart.fillText('0%',17,86);
    chart.fillText('Slider position',202,108);
    chart.fillText('0%',48,104);
    chart.fillText('100%',430,104);
    function line(points,color,dashes) {
      chart.beginPath();
      points.forEach((v,i) => i ? chart.lineTo(x(i),y(v)) : chart.moveTo(x(i),y(v)));
      chart.strokeStyle=color; chart.lineWidth=2; chart.setLineDash(dashes); chart.stroke();
    }
    chart.strokeStyle='#474c53';chart.setLineDash([]);chart.strokeRect(50,14,400,71);
    line(levels,'#85e2bb',[]);
    if (curve.name !== 'factory') {
      line([0,...[1,2,3,4,5].map(i => brightness.driveAt(factory,i))],'#a1a7ad',[4,4]);
      chart.fillText('Dashed: firmware default',58,30);
    }
    chart.setLineDash([]);
    chart.beginPath(); chart.arc(x(step),y(levels[step]),4,0,Math.PI*2);
    chart.fillStyle='#e0fff2';chart.fill();
    sweep.textContent = previewStep ? 'Stop preview' : 'Preview all levels';
  }
  function refresh() { render(); redrawEffect(); }
  function cancel() { clearInterval(timer); previewStep=0; }
  function startSweep() {
    cancel();
    previewStep=1;
    refresh();
    timer=setInterval(() => {
      if (++previewStep > 5) cancel();
      refresh();
    },650);
  }
  sweep.onclick = () => { if (previewStep) { cancel();refresh(); } else startSweep(); };
  for (let i=0;i<4;i++) {
    const label=document.createElement('label');
    const input=document.createElement('input');
    const output=document.createElement('output');
    input.type='range';input.min='0';input.max='1000';input.step='1';
    input.setAttribute('aria-label','LED drive at '+(i+1)*20+'% slider position');
    label.append((i+1)*20+'% slider',input,output);
    fields.append(label);inputs.push({input,output});
    input.oninput=() => {
      cancel();
      const lo=i===0 ? 0 : customPoints[i-1];
      const hi=i===3 ? 1000 : customPoints[i+1];
      customPoints[i]=Math.max(lo,Math.min(hi,Number(input.value)));
      refresh();
    };
  }
  select.onchange = () => {
    cancel();
    if (select.value==='custom' && !customPoints) customPoints=[...brightness.pointsFor(previous)];
    previous=value();
    if (Number(slider.value)===5 && !matchMedia('(prefers-reduced-motion: reduce)').matches) startSweep();
    else refresh();
  };
  slider.addEventListener('input',() => {cancel();refresh();});
  render();
  return {
    value,
    gain:() => gain,
    cancel:() => {cancel();render();},
    load(curve = factory) {
      cancel();
      select.value=curve.name;
      customPoints=curve.name==='custom' ? [...curve.points] : null;
      previous=value();render();
    },
  };
}
