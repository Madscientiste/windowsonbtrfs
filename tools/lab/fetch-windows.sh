#!/usr/bin/env bash
# Build a Windows 10 or 11 Pro install ISO from Microsoft's Windows Update catalogue.
# Usage: tools/lab/fetch-windows.sh 10|11
# Output: .lab/iso/win<N>.iso, plus win<N>.iso.sha256 and win<N>.build (the build number).
#
# The catalogue lookup follows quickemu's quickget (MIT licence), as of 2026-12. The browser
# download page needs a session that scripts can no longer get.
set -euo pipefail

RELEASE="${1:?usage: fetch-windows.sh 10|11}"
LOCALE="en-us"
. "$(dirname "$0")/env.sh"
OUT="$LAB/iso"
CACHE="$OUT/cache"
THREADS="${THREADS:-6}" # each one can take several hundred MB of memory
mkdir -p "$CACHE"

for tool in curl jq cabextract wimapply wimexport wiminfo wimsplit xorriso sha256sum sha1sum; do
    command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done

CAT="$(mktemp -d)"
trap 'rm -rf "$CAT"' EXIT

echo "[1/6] Reading the Windows $RELEASE catalogue"
case "$RELEASE" in
11)
    # The metadata service's certificate chains to Microsoft Root Certificate Authority 2011,
    # which is not in common trust stores.
    resp="$(curl --disable --silent --fail --max-filesize 100K --proto =https \
        --cacert "$ROOT/tools/lab/certs/microsoft-root-2011.pem" \
        --header "Content-Type: application/json" \
        --data '{"Products":"PN=Windows.Products.Cab.amd64&V=0.0.0.0","DeviceAttributes":"DUScan=1;OSVersion=10.0.26100.1"}' \
        -- "https://fe3.delivery.mp.microsoft.com/UpdateMetadataService/updates/search/v1/bydeviceinfo")"
    digest="$(jq -r '.[0].FileLocations[0].Digest' <<<"$resp" | base64 -d | od -An -tx1 | tr -d ' \n')"
    url="$(jq -r '.[0].FileLocations[0].Url' <<<"$resp")"
    [ "${#digest}" -eq 64 ] || { echo "no catalogue digest" >&2; exit 1; }
    # The cab comes over plain HTTP, so the digest from the metadata service is its only check.
    curl --disable --silent --fail --max-filesize 1M --proto =http,https -o "$CAT/products.cab" -- "$url"
    echo "$digest  $CAT/products.cab" | sha256sum -c --quiet
    ;;
10)
    curl --disable --silent --location --fail --max-filesize 1M --proto =https --proto-redir =https \
        -o "$CAT/products.cab" -- "https://go.microsoft.com/fwlink/?LinkId=841361"
    ;;
*) echo "release must be 10 or 11" >&2; exit 1 ;;
esac
cabextract -q -F products.xml -d "$CAT" "$CAT/products.cab"

read -r URL SIZE HASH < <(awk -v lang="$LOCALE" '
    { sub(/\r$/, "") }
    /<File id/ { l = e = a = s = h = p = "" }
    /<LanguageCode>/ { l = $0; gsub(/.*<LanguageCode>|<\/LanguageCode>.*/, "", l) }
    /<Edition>/ { e = $0; gsub(/.*<Edition>|<\/Edition>.*/, "", e) }
    /<Architecture>/ { a = $0; gsub(/.*<Architecture>|<\/Architecture>.*/, "", a) }
    /<Size>/ { s = $0; gsub(/.*<Size>|<\/Size>.*/, "", s) }
    /<Sha(1|256)>/ { h = $0; gsub(/.*<Sha(1|256)>|<\/Sha(1|256)>.*/, "", h) }
    /<FilePath>/ { p = $0; gsub(/.*<FilePath>|<\/FilePath>.*/, "", p) }
    /<\/File>/ && l == lang && e == "Professional" && a == "x64" { print p, s, h; exit }' "$CAT/products.xml")

ESD="${URL##*/}"
# The catalogue is outside input: check its values before using them in paths and maths.
[[ "$SIZE" =~ ^[0-9]+$ && "$HASH" =~ ^([[:xdigit:]]{40}|[[:xdigit:]]{64})$ && "$ESD" =~ ^[[:alnum:]._-]+\.esd$ ]] \
    || { echo "bad catalogue entry: $URL $SIZE $HASH" >&2; exit 1; }
echo "      $ESD ($((SIZE / 1048576)) MiB)"

echo "[2/6] Downloading the ESD image"
tries=0
[ "$(stat -c %s "$CACHE/$ESD" 2>/dev/null || echo 0)" -eq "$SIZE" ] && echo "      already downloaded" ||
until curl --disable --fail --location --proto =http,https --max-filesize "$SIZE" --continue-at - \
    --progress-bar -o "$CACHE/$ESD" -- "$URL"; do
    tries=$((tries + 1))
    [ "$tries" -lt 10 ] || { echo "download failed 10 times" >&2; exit 1; }
done

echo "[3/6] Checking its hash"
if [ "${#HASH}" -eq 64 ]; then sum=sha256sum; else sum=sha1sum; fi
echo "${HASH,,}  $CACHE/$ESD" | "$sum" -c --quiet

TREE="$CACHE/tree-$RELEASE"
rm -rf "$TREE"
echo "[4/6] Extracting the setup media"
# ESD images: 1 is the setup media, 2 is Windows PE, 3 is Windows Setup, then the editions.
wimapply "$CACHE/$ESD" 1 "$TREE" >/dev/null
echo "[5/6] Exporting Windows PE, Windows Setup and the Pro edition"
wimexport "$CACHE/$ESD" 2 "$TREE/sources/boot.wim" --compress=LZX --threads="$THREADS" >/dev/null
wimexport "$CACHE/$ESD" 3 "$TREE/sources/boot.wim" --compress=LZX --threads="$THREADS" --boot >/dev/null
INDEX="$(wiminfo "$CACHE/$ESD" | awk '/^Index:/{i=$2} /^Edition ID:/{if ($3 == "Professional" && !n++) print i}')"
BUILD="$(wiminfo "$CACHE/$ESD" "$INDEX" | awk -F': *' '/^Build:/{b=$2} /^Service Pack Build:/{print b"."$2}')"
wimexport "$CACHE/$ESD" "$INDEX" "$TREE/sources/install.esd" --compress=LZMS --threads="$THREADS" --solid >/dev/null
# ISO 9660 cannot hold a file over 4 GiB, and Windows Setup reads split .swm files fine.
# wimlib cannot split a solid image, so a large one is exported again without solid mode.
if [ "$(stat -c %s "$TREE/sources/install.esd")" -ge 4294967296 ]; then
    rm "$TREE/sources/install.esd"
    wimexport "$CACHE/$ESD" "$INDEX" "$TREE/sources/install.wim" --compress=LZX --threads="$THREADS" >/dev/null
    wimsplit "$TREE/sources/install.wim" "$TREE/sources/install.swm" 3800 >/dev/null
    rm "$TREE/sources/install.wim"
fi

echo "[6/6] Building win$RELEASE.iso (build $BUILD)"
xorriso -as mkisofs -quiet -iso-level 3 -J -joliet-long -V CCCOMA_X64FRE \
    -b boot/etfsboot.com -no-emul-boot -boot-load-size 8 \
    -eltorito-alt-boot -e efi/microsoft/boot/efisys_noprompt.bin -no-emul-boot \
    -o "$OUT/win$RELEASE.iso.part" "$TREE"
mv "$OUT/win$RELEASE.iso.part" "$OUT/win$RELEASE.iso"
rm -rf "$TREE"
(cd "$OUT" && sha256sum "win$RELEASE.iso" >"win$RELEASE.iso.sha256")
echo "$BUILD" >"$OUT/win$RELEASE.build"
echo "Done: $OUT/win$RELEASE.iso"
