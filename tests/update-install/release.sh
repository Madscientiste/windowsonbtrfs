# shellcheck shell=bash
# Makes releases for the tests of wob-update.exe. Source it after tools/lab/env.sh, with the run's folder in $RUN and a
# temporary one in $TMP.
SIGN="$ROOT/tests/update/sign.py"

# build_programs: version 0.1.0 in job/old, and 0.2.0 in new.
build_programs() {
    mkdir -p "$RUN/job/old" "$RUN/new"
    WOB_UPDATE_TEST_KEY="$("$SIGN" key "$TMP/key.pem")"
    export WOB_UPDATE_TEST_KEY WOB_UPDATE_TEST_SERVER=8080
    "$ROOT/apps/recovery/build.sh" "$RUN/job/old/wob-snapshot.exe"
    "$ROOT/apps/manager/build.sh" "$RUN/job/old"
    WOB_VERSION=0.1.0 "$ROOT/apps/updater/build.sh" "$RUN/job/old/wob-update.exe"
    WOB_VERSION=0.2.0 "$ROOT/apps/updater/build.sh" "$RUN/new/wob-update.exe"
    # Nothing here starts wob-setup.exe, so any program does. A byte after the end of a program changes nothing but its checksum.
    cp "$RUN/job/old/wob-snapshot.exe" "$RUN/job/old/wob-setup.exe"
    for name in wob-snapshot wob-manager wob-setup; do
        cp "$RUN/job/old/$name.exe" "$RUN/new/"
        printf 2 >>"$RUN/new/$name.exe"
    done
    # Version 0.1.0 does not have these two yet.
    for name in wob-logs wob-resize; do
        cp "$RUN/new/wob-snapshot.exe" "$RUN/new/$name.exe"
        printf %s "$name" >>"$RUN/new/$name.exe"
    done
}

# sign_driver FOLDER IN OUT TEXT: FOLDER has the certificate. The text makes each driver different.
sign_driver() {
    docker run --rm --network none --user "$(id -u):$(id -g)" -v "$1:/key:ro" -v "$RUN/new:/new" lab-winbtrfs \
        osslsigncode sign -ph -h sha256 -n "$4" -certs /key/cert.pem -key /key/key.pem -in "/new/$2" -out "/new/$3" >/dev/null
}

# release VERSION DRIVER [LOADER]
release() {
    local to="$RUN/releases/v$1" file
    mkdir -p "$to"
    cp "$RUN/new/"*.exe "$to/"
    cp "$RUN/new/$2" "$to/btrfs.sys"
    [ -z "${3:-}" ] || cp "$RUN/new/$3" "$to/loader.efi"
    [ -z "${3:-}" ] || cp "$RUN/new/$3" "$to/btrfs.efi"
    for file in "$to"/*; do
        jq -n --arg name "$(basename "$file")" --argjson size "$(stat -c %s "$file")" \
            --arg sha256 "$(sha256sum <"$file" | cut -d' ' -f1)" '$ARGS.named'
    done | jq -s --arg version "$1" \
        '{product: "Windows on btrfs", $version, changes: ["For the test."], files: .}' >"$TMP/update.json"
    mv "$TMP/update.json" "$to/"
    "$SIGN" sign "$TMP/key.pem" "$to/update.json"
}

# give_releases VERSION...: puts these on the list of the server in the VM.
give_releases() {
    printf '%s\n' "$@" >"$RUN/list.txt"
    mcopy -s -o -i "$RUN/vm/job.img@@1M" "$RUN/releases" "$RUN/list.txt" ::/job/
}
