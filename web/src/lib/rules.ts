/** Yöntem ve sunum sayfalarının ortak metinleri. */

export const LIMITS = [
	'Rekor tahminin metnini değil özetini tutar. Metin, GitHub’a gönderildiği anda ilan edilmiş olur.',
	'Rekor’un arama dizini, listenin eksiksiz olduğunun kriptografik kanıtı değildir.',
	'Açıklanmamış başka bir anahtarla paralel bir zincir tutulduğu bu yöntemle dışlanamaz. Anahtarın parmak izi bu riski azaltmak için ilk kayıttan önce ilan edildi.',
	'İmza, 5070 sayılı Kanun’daki nitelikli elektronik imza değildir.',
	'Tek bir olay, tek bir varlık veya tek bir AI modeli için başarı hükmü verilmez.',
	'Haftalık tahmin pazar günü yapılır; sonuç, işlem yapılarak elde edilebilir kazanç değildir.',
	'AI panelinde 17 varlık sabit sırayla tek istemde sorulur ve istemde p0 referans olasılığı yer alır; örnekleme sıcaklığı komutta sabitlenmemiştir ve Gemini orta, diğer iki model yüksek düşünme bütçesiyle çalışır.',
	'X sorguları gönderi metnini okumaz; alay, olumsuzlama ve bağlama göre yön değiştiren kelimeler (ör. hedef, alım, calls) ile alıntı veya bot paylaşımları süzülmez.'
];

export const SITE_ORIGIN = 'https://nyeroglu.github.io/x-borsa-backtest';

export const CLONE = `git clone https://github.com/nyeroglu/x-borsa-backtest
cd x-borsa-backtest`;
export const VERIFY = 'cargo run --release -- verify --online --source';
export const DOCKER = `${CLONE}
docker build -t xborsa .
docker run --rm -v "$PWD":/repo:ro xborsa`;
export const TAMPER = 'cargo run --release -- demo-tamper';

export const EXPERT_RULES = [
	'Kişi başına haftada en fazla bir yayın, önceden yazılmış kuralla seçilir.',
	'İddia, yayından sonraki 48 saat içinde AI modellerinin yanıtlarıyla birlikte imzalanır. AI’a kişi ve görüş söylenmez.',
	'Başlangıç fiyatı iki taraf için de imzadan sonraki ilk kapanıştır.',
	'Koşullu, vadesiz veya başkasından aktarılan sözler puanlanmaz; sayısı ve nedeni gösterilir.',
	'20’den az puanlanan iddiası olan kişi için oran yerine “yetersiz veri” yazılır.'
];
