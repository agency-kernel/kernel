import { label } from './shared.ts';
export const show = () => (document.getElementById('out')!.textContent = label());
