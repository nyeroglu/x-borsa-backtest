#!/usr/bin/env bash
# Ubuntu 24.04 VPS'i hazırlar. root olarak çalıştırılır; tekrar çalıştırmak güvenlidir.
# --shared: başka servislerin de çalıştığı sunucu. Saat dilimi, SSH, güvenlik duvarı ve
# otomatik güncelleme ayarlarına dokunmaz, çalışan servisleri yeniden başlatmaz.
# Hiçbir sır sormaz, yazmaz ve ekrana basmaz. Elle yapılacaklar sonda listelenir.
set -euo pipefail

repo_https=https://github.com/nyeroglu/x-borsa-backtest.git
repo_ssh=git@github.com:nyeroglu/x-borsa-backtest.git
repo=/opt/xborsa
home=/var/lib/xborsa
etc=/etc/xborsa
omp_version=19.8.11
# https://api.github.com/meta içindeki resmî anahtar
github_key='github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl'

step() { printf '\n== %s\n' "$*"; }
die() {
    printf 'HATA: %s\n' "$*" >&2
    exit 1
}
as_xborsa() { runuser -u xborsa -- env -C "$home" HOME="$home" "$@"; }

shared=
case "$*" in
    '') ;;
    --shared) shared=1 ;;
    *) die "kullanım: install.sh [--shared]" ;;
esac

((EUID == 0)) || die "root olarak çalıştırın"
# shellcheck source=/dev/null
. /etc/os-release
[[ $ID == ubuntu && $VERSION_ID == 24.04 ]] || die "Ubuntu 24.04 gerekli"

if [[ -z $shared ]]; then
    # Parola girişi kapanacak; anahtarı olmayan sunucuda dışarıda kalınır.
    login=${SUDO_USER:-root}
    login_home=$(getent passwd "$login" | cut -d: -f6)
    grep -Eqs '(ssh-|ecdsa-|sk-)[a-z0-9@.-]+ AAAA' "$login_home/.ssh/authorized_keys" \
        || die "$login için SSH anahtarı yok; önce ssh-copy-id ile ekleyin"
fi

step "Paketler"
export DEBIAN_FRONTEND=noninteractive
packages=(age build-essential ca-certificates curl git openssh-client openssl rclone rustup)
if [[ -n $shared ]]; then
    export NEEDRESTART_MODE=l # yalnız listeler
else
    packages+=(ufw unattended-upgrades)
fi
apt-get update -q
apt-get install -yq --no-install-recommends "${packages[@]}"

if [[ -z $shared ]]; then
    step "Saat"
    timedatectl set-timezone UTC
    timedatectl set-ntp true

    step "SSH: yalnız anahtar"
    # sshd ilk gördüğü değeri kullanır; 00- öneki cloud-init dosyasından önce gelir.
    cat >/etc/ssh/sshd_config.d/00-xborsa.conf <<'EOF'
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin prohibit-password
X11Forwarding no
EOF
    mkdir -p /run/sshd
    sshd -t
    systemctl try-reload-or-restart ssh.service

    step "Güvenlik duvarı: yalnız SSH"
    ufw default deny incoming
    ufw default allow outgoing
    while read -r port; do ufw allow "$port/tcp"; done < <(sshd -T | awk '$1 == "port" { print $2 }')
    ufw --force enable

    step "Otomatik güvenlik güncellemeleri"
    cat >/etc/apt/apt.conf.d/52xborsa <<'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-Time "04:30";
EOF
fi

step "Kullanıcı ve depo"
id xborsa &>/dev/null || useradd --system --user-group --create-home --home-dir "$home" --shell /bin/bash xborsa
chmod 700 "$home"
as_xborsa mkdir -p -m 700 "$home/.ssh"
if [[ ! -f $home/.ssh/deploy ]]; then
    as_xborsa ssh-keygen -q -t ed25519 -N '' -C xborsa-vps -f "$home/.ssh/deploy"
fi
as_xborsa tee "$home/.ssh/known_hosts" >/dev/null <<<"$github_key"
as_xborsa tee "$home/.ssh/config" >/dev/null <<EOF
Host github.com
    IdentityFile $home/.ssh/deploy
    IdentitiesOnly yes
    StrictHostKeyChecking yes
EOF
if [[ ! -d $repo/.git ]]; then
    install -d -o xborsa -g xborsa -m 755 "$repo"
    as_xborsa git clone "$repo_https" "$repo"
fi
# Okuma herkese açık adresten; yazma yalnız bu depoya yetkili deploy key ile.
as_xborsa git -C "$repo" remote set-url --push origin "$repo_ssh"
as_xborsa git -C "$repo" config user.name nyeroglu
as_xborsa git -C "$repo" config user.email "$(as_xborsa git -C "$repo" log -1 --format=%ae -- ledger/events)"
as_xborsa mkdir -p -m 700 "$repo/private"

step "omp $omp_version"
case $(uname -m) in
    x86_64) omp_file=omp-linux-x64 omp_sha=9cd33b371410ebbffb362b85fe7243161371a7c3810ce663a2216bc57e8e1936 ;;
    aarch64) omp_file=omp-linux-arm64 omp_sha=43be50d7614ed50e2cd9f8f8056d26980ec02d0e6836a4aadcf23fa6d7d7b03f ;;
    *) die "desteklenmeyen işlemci: $(uname -m)" ;;
esac
if ! sha256sum --status -c <<<"$omp_sha  /usr/local/bin/omp" 2>/dev/null; then
    download=$(mktemp)
    curl -fsSL -o "$download" \
        "https://github.com/can1357/oh-my-pi/releases/download/v$omp_version/$omp_file"
    sha256sum --quiet -c <<<"$omp_sha  $download"
    install -m 755 "$download" /usr/local/bin/omp
    rm -f "$download"
fi
as_xborsa mkdir -p -m 700 "$home/.omp/agent"
install -o xborsa -g xborsa -m 600 "$repo/deploy/omp-models.yml" "$home/.omp/agent/models.yml"

step "Sır dosyaları (boş; siz dolduracaksınız)"
install -d -m 700 "$etc" "$etc/credentials"
for name in x-bearer gemini orcarouter youtube; do
    [[ -e $etc/credentials/$name ]] || install -m 600 /dev/null "$etc/credentials/$name"
done
[[ -e $etc/backup.env ]] || install -m 600 "$repo/deploy/backup.env.example" "$etc/backup.env"

step "Servisler"
install -m 755 "$repo/deploy/xborsa-run" "$repo/deploy/xborsa-backup" /usr/local/bin/
install -m 644 "$repo"/deploy/systemd/xborsa* /etc/systemd/system/
systemctl daemon-reload

step "Derleme (ilk seferde birkaç dakika)"
/usr/local/bin/xborsa-run verify --online || echo "UYARI: verify geçmedi; yukarıdaki çıktıyı okuyun"

cat <<EOF

Kurulum bitti. Zamanlayıcılar bilerek KAPALI.
Elle yapılacaklar (ayrıntı: docs/vps-kurulum.md):

1. GitHub > depo > Settings > Deploy keys > Add deploy key, "Allow write access" işaretli.
   Eklenecek açık anahtar:
   $(cat "$home/.ssh/deploy.pub")
2. X Bearer Token: nano $etc/credentials/x-bearer
3. Gemini ve OrcaRouter anahtarları: nano $etc/credentials/gemini
                                     nano $etc/credentials/orcarouter
4. omp girişi: sudo -iu xborsa omp login openai-codex
5. Yedek ayarı: nano $etc/backup.env
6. İmza anahtarı devri: VPS'te keygen, Mac'te key-add. Devirden sonra yalnız VPS yazar.
7. En son: systemctl enable --now xborsa-{live-run,close-week,settle,backup}.timer
EOF
