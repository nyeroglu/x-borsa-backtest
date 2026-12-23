# Qwen3-32B geriye dönük yeniden oynatma: çalıştırma rehberi

Destekleyici sonuçtur; H1 ve H2'ye girmez ve canlı seriyle karşılaştırılmaz. Ayarlar `configs/qwen-replay.json` dosyasındadır.

- 82 hafta: 2 Haziran 2025 – 25 Aralık 2026. İki endeks ve 8 Ocak 2027 için seçilen 15 kontrat.
- 61 kapanışı olmayan varlık o hafta sorulmaz, nedeniyle `missing` alanına yazılır.
- Endekste `p0`, ilk haftadan önceki haftaların yükseliş oranıdır; emtiada 0,50.
- Düşünme modu kapalıdır. Model kartı, düşünme modunda `temperature=0` kullanılmamasını söyler, çünkü yanıt sonsuz tekrara girebilir.

## 1. Çalıştırmadan önce

1. Girdi, 25 Aralık 2026 kapanışından sonra kendi makinemizde `xborsa qwen input` ile üretilir: `artifacts/qwen/input.json`.
2. `llama_cpp_commit` (40 karakter) ve `gpu` alanları doldurulur. Boşsa program çalışmaz.
3. Yapılandırma commit edilir; yapılandırma, girdi ve istem kodunun özetleri deftere imzalanır. Sonra değiştirilmez.

## 2. GPU makinesi

En az 32 GB GPU belleği gerekir. Makineye depo, sır, X sayımı veya uzman verisi kopyalanmaz; yalnız model sunucusu çalışır.

```sh
# <commit>: configs/qwen-replay.json içindeki llama_cpp_commit
git clone https://github.com/ggml-org/llama.cpp && cd llama.cpp
git checkout <commit>
cmake -B build -DGGML_CUDA=ON && cmake --build build --config Release -j --target llama-server
cd ..

curl -LO https://huggingface.co/Qwen/Qwen3-32B-GGUF/resolve/938a7432affaec9157f883a87164e2646ae17555/Qwen3-32B-Q4_K_M.gguf
echo "efd971561896866f0e910cce52761ca77b1b138090c7f15fe284676d57d1f689  Qwen3-32B-Q4_K_M.gguf" | sha256sum -c

nvidia-smi --query-gpu=name,driver_version --format=csv
./llama.cpp/build/bin/llama-server -m Qwen3-32B-Q4_K_M.gguf --host 127.0.0.1 --port 8080 \
  -ngl 99 -c 32768 -np 1 --jinja
```

Model dosyasının adı değiştirilmez. Program, sunucunun bildirdiği derleme commit'ini ve dosya adını denetler; dosya özetini denetleyemez. Bu yüzden `sha256sum` çıktısı saklanır.

## 3. Yeniden oynatma

Program kendi makinemizde çalışır, sunucuya SSH tüneliyle bağlanır:

```sh
ssh -N -L 8080:127.0.0.1:8080 <gpu-makinesi>
```

Sunucu adresi `http://127.0.0.1:8080` olur. Sırasıyla:

1. `xborsa qwen replay cikti.jsonl` bütün haftaları sorar ve JSONL dosyasına yazar. Kesilirse aynı komut kaldığı yerden sürer. Yapılandırma, girdi veya sunucu derlemesi değişmişse durur.
2. `xborsa qwen replay tekrar.jsonl --repeat` ilk 20 istemi ayrı bir dosyaya yeniden sorar.
3. `xborsa qwen compare cikti.jsonl tekrar.jsonl` metni farklı haftaları ve en büyük olasılık farkını verir.
4. `xborsa qwen score cikti.jsonl` puanları `results/qwen.json` dosyasına yazar.

Geçersiz yanıt yeniden sorulmaz, `error` alanıyla kalır. Sunucu hatasında satır yazılmaz; istem bağlam sınırını aşarsa da sunucu hata verir ve çalışma durur.

## 4. Kapanış

İki JSONL dosyasının özeti alınır, GPU makinesi silinir ve silindiği hPanel'de görülür. Boşta duran makine de ücret yazar.
