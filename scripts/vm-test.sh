#!/usr/bin/env bash
#
# Boot BitUI in a throwaway Arch VM and look at it.
#
# The development machine always has a Wayland session, fonts, and a
# desktop already set up. A fresh Arch install has none of those, and
# every assumption that holds here and not there is invisible until
# somebody reboots into a black screen. That happened. This is how to
# not let it happen again.
#
# It needs nothing installed as root: qemu talks to /dev/kvm, cloud-init
# gets its config from the SMBIOS serial over a local HTTP server, and
# everything else happens inside the guest.
#
#   scripts/vm-test.sh            build the payload, boot, install, shoot
#   scripts/vm-test.sh --shell    leave it running and print how to ssh in
#
set -euo pipefail
cd "$(dirname "$0")/.."

HERE=.vmtest
IMAGE_URL=https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2
PORT=8000
KEEP=0
[[ ${1:-} == --shell ]] && KEEP=1

mkdir -p "$HERE/serve"
cd "$HERE"

if [[ ! -f arch-cloud.qcow2 ]]; then
  echo "fetching the Arch cloud image (about 550 MB)"
  curl -sSL --retry 3 -o arch-cloud.qcow2 "$IMAGE_URL"
fi

[[ -f vmkey ]] || ssh-keygen -q -t ed25519 -N '' -f vmkey

# The payload: the installer, its data, and the release binaries. The
# guest installs with --no-build, so it needs no Rust toolchain and the
# test takes a minute instead of twenty.
rm -rf payload && mkdir -p payload/{scripts,data,target/release}
cp ../scripts/install.sh payload/scripts/
cp -r ../data/applications payload/data/
for binary in bitui-compositor bitui-settings bitui-terminal bitui-files bitui-greeter; do
  cp "../target/release/$binary" payload/target/release/ 2>/dev/null \
    || { echo "missing target/release/$binary — cargo build --release --workspace first"; exit 1; }
done
tar -czf serve/bitui.tar.gz -C payload .

cat > serve/meta-data <<EOF
instance-id: bitui-test
local-hostname: bitui-test
EOF

# Deliberately minimal: no fonts and no desktop, so the install is
# tested against the machine BitUI actually has to come up on.
cat > serve/user-data <<EOF
#cloud-config
users:
  - name: tester
    sudo: ALL=(ALL) NOPASSWD:ALL
    shell: /bin/bash
    ssh_authorized_keys:
      - $(cat vmkey.pub)
packages: [greetd, seatd, mesa, libinput, libxkbcommon, wayland, ttf-dejavu]
runcmd:
  - [ sh, -c, "curl -sSf http://10.0.2.2:$PORT/bitui.tar.gz -o /tmp/b.tar.gz" ]
  - [ sh, -c, "mkdir -p /opt/bitui && tar -xzf /tmp/b.tar.gz -C /opt/bitui" ]
  - [ sh, -c, "bash /opt/bitui/scripts/install.sh --no-build --greeter --yes > /var/log/bitui-install.log 2>&1; echo EXIT=\$? >> /var/log/bitui-install.log" ]
final_message: "BITUI VM READY"
EOF

(cd serve && python3 -m http.server "$PORT" --bind 127.0.0.1 > ../httpd.log 2>&1) &
HTTPD=$!
cleanup() {
  kill "$HTTPD" 2>/dev/null || true
  (( KEEP )) || pkill -f 'qemu-system-x86_64.*test.qcow2' 2>/dev/null || true
}
trap cleanup EXIT

rm -f test.qcow2 serial.log qmp.sock
qemu-img create -f qcow2 -b arch-cloud.qcow2 -F qcow2 test.qcow2 12G >/dev/null

qemu-system-x86_64 \
  -enable-kvm -m 2048 -smp 2 -cpu host \
  -drive file=test.qcow2,if=virtio,format=qcow2 \
  -device virtio-gpu-pci \
  -netdev user,id=n0,hostfwd=tcp:127.0.0.1:2222-:22 \
  -device virtio-net-pci,netdev=n0 \
  -smbios "type=1,serial=ds=nocloud-net;s=http://10.0.2.2:$PORT/" \
  -display none -serial file:serial.log -qmp unix:qmp.sock,server,nowait &

echo "booting; cloud-init installs BitUI and enables greetd"
for _ in $(seq 1 60); do
  grep -aq 'BITUI VM READY' serial.log 2>/dev/null && break
  sleep 5
done

ssh_vm() {
  ssh -i vmkey -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o LogLevel=ERROR -p 2222 tester@127.0.0.1 "$@"
}

echo "--- what the installer did ---"
ssh_vm 'sudo cat /var/log/bitui-install.log' | tail -20

echo "--- rebooting into the login screen ---"
ssh_vm 'sudo systemctl reboot' || true
sleep 45

python3 - <<'PY'
import json, socket
s = socket.socket(socket.AF_UNIX); s.connect("qmp.sock")
f = s.makefile("rw"); f.readline()
for msg in ({"execute": "qmp_capabilities"},
            {"execute": "screendump", "arguments": {"filename": "login.ppm"}}):
    f.write(json.dumps(msg) + "\n"); f.flush(); f.readline()
print("wrote .vmtest/login.ppm")
PY
command -v ffmpeg >/dev/null && ffmpeg -y -loglevel error -i login.ppm login.png \
  && echo "wrote .vmtest/login.png"

if (( KEEP )); then
  trap - EXIT; kill "$HTTPD" 2>/dev/null || true
  echo "still running. ssh -i $PWD/vmkey -p 2222 tester@127.0.0.1"
  echo "stop it with: pkill -f 'qemu-system-x86_64.*test.qcow2'"
fi
