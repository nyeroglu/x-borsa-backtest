import { live } from '#lib/server/data.ts';

export const load = () => ({ experts: live.experts ?? null });
