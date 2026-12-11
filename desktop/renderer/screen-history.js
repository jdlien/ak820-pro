// One acknowledged upload per Studio installation. Store prepared display pixels
// so restoration needs neither the source file nor another write to the board.
function access(mode, operation) {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open('ak820-screen', 1);
    open.onupgradeneeded = () => open.result.createObjectStore('preview');
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction('preview', mode);
      const request = operation(tx.objectStore('preview'));
      tx.oncomplete = () => { db.close(); resolve(request.result); };
      tx.onabort = () => { db.close(); reject(tx.error || new Error('Preview storage unavailable')); };
    };
  });
}

export function saveScreen(record) {
  return access('readwrite', store => store.put(record, 'last-upload'));
}

export async function loadScreen() {
  const item = await access('readonly', store => store.get('last-upload'));
  if (!item || !Array.isArray(item.previews) || !item.previews.length || item.previews.length > 243 ||
      !item.previews.every(frame => frame instanceof ImageData && frame.width === 128 && frame.height === 128) ||
      !Number.isInteger(item.interval) || item.interval < 2 || item.interval > 510) return null;
  return item;
}
