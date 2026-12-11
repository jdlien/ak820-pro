// Ordered RGB stops. The last stop blends back into the first during playback.
import presets from '../src/palettes.cjs';
const storageKey = 'ak820.user-palettes';
const validColors = stops => Array.isArray(stops) && stops.length >= 2 && stops.length <= 8 &&
  stops.every(color => typeof color === 'string' && /^#[a-f0-9]{6}$/i.test(color));

export function setupPalettes(changed, report) {
  const el = id => document.getElementById(id);
  const picker = el('light-palette');
  const dialog = el('palette-editor');
  let saved = [];
  let keyboardPalette;
  try {
    const entries = JSON.parse(localStorage.getItem(storageKey));
    if (Array.isArray(entries)) saved = entries.filter(p => p && typeof p.name === 'string' &&
      p.name.trim() && typeof p.id === 'string' && p.id.startsWith('user-') && validColors(p.colors));
  } catch { /* A fresh profile can always use the presets. */ }
  const active = () => saved.find(p => p.id === picker.value);
  const colors = () => Object.hasOwn(presets, picker.value) ? presets[picker.value] :
    active()?.colors || (picker.value === 'keyboard' ? keyboardPalette : undefined);
  const rainbow = ['#ff0000', '#ffff00', '#00ff00', '#00ffff', '#0000ff', '#ff00ff'];
  let singleColor = '#46d7ae';

  function swatches(stops) {
    const strip = document.createElement('span');
    strip.className = 'palette-swatches';
    strip.setAttribute('aria-hidden', 'true');
    for (const color of stops) {
      const swatch = document.createElement('span');
      swatch.style.backgroundColor = color;
      strip.append(swatch);
    }
    return strip;
  }
  function option(id, name, stops) {
    const element = document.createElement('option');
    element.value = id;
    element.append(document.createTextNode(name), swatches(stops));
    return element;
  }
  function group(label, entries) {
    const element = document.createElement('optgroup');
    element.label = label;
    for (const [id, name, stops] of entries) element.append(option(id, name, stops));
    return element;
  }
  function refresh(value) {
    const button = picker.firstElementChild;
    picker.replaceChildren(button, option('single', 'Single color', [singleColor]),
      option('native', 'Classic rainbow', rainbow),
      group('Studio presets', Object.entries(presets).map(([name, stops]) => [name, name, stops])));
    if (saved.length) picker.append(group('My palettes', saved.map(p => [p.id, p.name, p.colors])));
    if (keyboardPalette) picker.append(option('keyboard', 'Keyboard palette', keyboardPalette));
    picker.value = value;
  }
  refresh('single');
  picker.onchange = changed;
  let draft = [];
  function renderDraft() {
    el('palette-stops').replaceChildren(...draft.map((color,index) => {
      const label = document.createElement('label');
      const input = document.createElement('input');
      const code = document.createElement('span');
      input.type = 'color';
      input.value = color;
      input.setAttribute('aria-label','Color ' + (index + 1));
      code.textContent = color.toUpperCase();
      input.oninput = () => { draft[index] = input.value; code.textContent = input.value.toUpperCase(); };
      label.append(input,code);
      return label;
    }));
    el('add-stop').disabled = draft.length >= 8;
    el('remove-stop').disabled = draft.length <= 2;
  }
  el('edit-palette').onclick = () => {
    draft = [...(colors() || presets['Vivid Rainbow'])];
    el('palette-name').value = active()?.name || '';
    el('palette-error').textContent = '';
    renderDraft();
    dialog.showModal();
  };
  el('add-stop').onclick = () => { if (draft.length < 8) draft.push(draft.at(-1)); renderDraft(); };
  el('remove-stop').onclick = () => { if (draft.length > 2) draft.pop(); renderDraft(); };
  el('cancel-palette').onclick = () => dialog.close();
  el('palette-form').onsubmit = event => {
    event.preventDefault();
    const name = el('palette-name').value.trim();
    if (!name) { el('palette-name').focus(); return; }
    const existing = active();
    const id = existing?.name === name ? existing.id : 'user-' + crypto.randomUUID();
    if (saved.some(p => p.id !== id && p.name.toLowerCase() === name.toLowerCase())) {
      el('palette-error').textContent = 'Choose a different name or open the saved palette to edit it.';
      return;
    }
    const next = [...saved.filter(p => p.id !== id),{id,name,colors:[...draft]}];
    try { localStorage.setItem(storageKey,JSON.stringify(next)); }
    catch { el('palette-error').textContent = 'Studio could not save this palette on this computer.'; return; }
    saved = next;
    refresh(id); dialog.close(); changed();
    report('Saved ' + name + ' to My palettes.');
  };
  return {
    colors, get value() { return picker.value; },
    select(value) { picker.value = value; },
    selectColors(stops) {
      if (stops===undefined) { picker.value='native';return; }
      if (stops===null) { picker.value='single';return; }
      const preset=Object.keys(presets).find(name=>JSON.stringify(presets[name])===JSON.stringify(stops));
      if (preset) picker.value=preset;
      else {
        const local = saved.find(p => p.colors.every((color, i) => color.toLowerCase() === stops[i]) && p.colors.length === stops.length);
        if (local) picker.value = local.id;
        else { keyboardPalette=[...stops];refresh('keyboard'); }
      }
    },
    setSingleColor(color) {
      if (singleColor === color) return;
      singleColor = color;
      const selected = picker.value;
      picker.options[0].replaceWith(option('single', 'Single color', [color]));
      picker.value = selected;
    },
  };
}
