#!/bin/sh
# Unit test for install-bootimg.sh rollback pinning.
# No device, no root. Run: tests/unit/install-bootimg-pin-test.sh
set -u
repo=$(cd "$(dirname "$0")/../.." && pwd)
source_script="$repo/hardware/ubiquiti-uck-g2-plus/boot/install-bootimg.sh"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
pass=0; fail=0
ok()  { echo "PASS: $*"; pass=$((pass+1)); }
bad() { echo "FAIL: $*"; fail=$((fail+1)); }

mkdir -p "$t/bin" "$t/system/dtbs"
printf 'kernel' > "$t/system/kernel"
printf 'console=ttyMSM0,115200n8' > "$t/system/kernel-params"
printf 'initrd' > "$t/system/initrd"
printf 'dtb' > "$t/system/dtbs/board.dtb"
mkdir -p "$t/store/fake-system"
previous_system="$t/store/fake-system"

cat > "$t/bin/abootimg" <<'EOF'
#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
    case "$1" in
        --create) shift; output=$1; shift ;;
        *) shift ;;
    esac
done
cp "$CK_NEW_IMAGE" "$output"
EOF
chmod +x "$t/bin/abootimg"

cat > "$t/pin-previous.sh" <<'EOF'
#!/bin/sh
set -eu
printf '%s\n' "$1" >> "$CK_PIN_LOG"
EOF
chmod +x "$t/pin-previous.sh"

# Expand the Nix placeholders so the production script can run in this test.
sed -e 's|@dtbName@|board.dtb|g' \
    -e "s|@pinPrevious@|$t/pin-previous.sh|g" \
    "$source_script" > "$t/install-bootimg.sh"
chmod +x "$t/install-bootimg.sh"

printf 'ANDROID!new-boot-image' > "$t/new.img"
printf 'ANDROID!old init=%s/init loglevel=4' "$previous_system" > "$t/old.img"

run_install() {
    env PATH="$t/bin:$PATH" \
        CK_BOOTDEV="$1" CK_BOOT_MAX_BYTES=1048576 CK_STATE="$2" \
        CK_NEW_IMAGE="$t/new.img" CK_PIN_LOG="$3" \
        sh "$t/install-bootimg.sh" "$t/system" > "$4" 2>&1
}

check_single_pin() {
    log=$1; expected=$2; label=$3
    calls=$(wc -l < "$log")
    actual=$(cat "$log")
    if [ "$calls" -eq 1 ] && [ "$actual" = "$expected" ]; then
        ok "$label"
    else
        bad "$label (calls=$calls, path=$actual)"
    fi
}

# A pending install must keep and pin its existing rollback image.
mkdir -p "$t/pending-state"
cp "$t/old.img" "$t/pending-state/previous.img"
touch "$t/pending-state/pending"
cp "$t/old.img" "$t/pending-boot"
: > "$t/pending-pins"
run_install "$t/pending-boot" "$t/pending-state" "$t/pending-pins" "$t/pending.out"
check_single_pin "$t/pending-pins" "$t/pending-state/previous.img" \
    "pins existing rollback image while a boot is pending"

# An already-installed image still needs to restore the rollback pin.
mkdir -p "$t/current-state"
cp "$t/old.img" "$t/current-state/previous.img"
touch "$t/current-state/pending"
cp "$t/new.img" "$t/current-boot"
: > "$t/current-pins"
run_install "$t/current-boot" "$t/current-state" "$t/current-pins" "$t/current.out"
check_single_pin "$t/current-pins" "$t/current-state/previous.img" \
    "pins existing rollback image when the partition already holds this image"

# With no pending boot, the current image is saved and the new copy is pinned.
mkdir -p "$t/saved-state"
cp "$t/old.img" "$t/saved-boot"
: > "$t/saved-pins"
run_install "$t/saved-boot" "$t/saved-state" "$t/saved-pins" "$t/saved.out"
saved_ok=0
cmp -s "$t/saved-state/previous.img" "$t/old.img" && saved_ok=1
if [ "$saved_ok" -eq 1 ]; then
    ok "saves the current image as previous.img"
else
    bad "saves the current image as previous.img"
fi
check_single_pin "$t/saved-pins" "$t/saved-state/previous.img" \
    "pins the newly saved rollback image"

echo "== result: $pass passed, $fail failed"
[ "$fail" -eq 0 ]
