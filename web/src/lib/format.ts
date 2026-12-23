/** Biçimler elle yazılır: sunucu ve tarayıcı aynı metni üretmek zorundadır. */

const MONTHS = [
	'Ocak', 'Şubat', 'Mart', 'Nisan', 'Mayıs', 'Haziran',
	'Temmuz', 'Ağustos', 'Eylül', 'Ekim', 'Kasım', 'Aralık'
];

export function num(value: number, digits = 0): string {
	const [int, frac] = Math.abs(value).toFixed(digits).split('.');
	const body = int.replace(/\B(?=(\d{3})+$)/g, '.') + (frac ? `,${frac}` : '');
	const zero = !/[1-9]/.test(body);
	return value < 0 && !zero ? `−${body}` : body;
}

/** Pozitif değerde `+` yazar. */
export function signed(value: number, digits = 2): string {
	const text = num(value, digits);
	return value > 0 && /[1-9]/.test(text) ? `+${text}` : text;
}

export function pct(ratio: number, digits = 1): string {
	const text = num(ratio * 100, digits);
	return text.startsWith('−') ? `−%${text.slice(1)}` : `%${text}`;
}

export function signedPct(ratio: number, digits = 1): string {
	const text = pct(ratio, digits);
	return ratio > 0 && /[1-9]/.test(text) ? `+${text}` : text;
}

export function price(value: number): string {
	return num(value, Math.abs(value) < 10 ? 4 : 2);
}

/** `2026-12-24` → `24 Aralık 2026` */
export function day(date: string): string {
	const [y, m, d] = date.split('-').map(Number);
	return `${d} ${MONTHS[m - 1]} ${y}`;
}

/** `2026-12-24` → `24.12.2026` */
export function shortDay(date: string): string {
	return date.split('-').reverse().join('.');
}

/** Europe/Istanbul 2016'dan beri sabit UTC+3'tür. */
export function time(instant: string, seconds = false): string {
	const iso = new Date(Date.parse(instant) + 3 * 3_600_000).toISOString();
	return `${day(iso.slice(0, 10))} ${iso.slice(11, seconds ? 19 : 16)} TSİ`;
}

/** İki an arasındaki süre: `1 gün 1 saat`, `23 saat 28 dakika`. */
export function span(from: string, to: string): string {
	const minutes = Math.floor((Date.parse(to) - Date.parse(from)) / 60_000);
	const parts: [number, string][] = [
		[Math.floor(minutes / 1440), 'gün'],
		[Math.floor(minutes / 60) % 24, 'saat'],
		[minutes % 60, 'dakika']
	];
	const shown = parts.filter(([n]) => n > 0).slice(0, 2);
	return shown.map(([n, unit]) => `${n} ${unit}`).join(' ') || '1 dakikadan az';
}

export function pValue(p: number): string {
	return p < 0.001 ? '< 0,001' : num(p, 3);
}
