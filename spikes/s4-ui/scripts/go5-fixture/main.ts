// Entry chunk: loads one module lazily, as the renderer does for screens.
document.getElementById('out')!.textContent = 'entry';
void import('./lazy.ts').then((m) => m.show());
