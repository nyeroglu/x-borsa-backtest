import { readFileSync } from 'node:fs';
import type { Live, Retro } from '../types.ts';

const read = (name: string) => JSON.parse(readFileSync(`static/data/${name}`, 'utf8'));

export const live: Live = read('live.json');
export const retro: Retro = read('retro.json');
