# shellcheck shell=bash
# With hooks of its own, a repository turns off the ones that a person has for all repositories. So ours run those first.

# global_hook NAME [ARGUMENT...]
global_hook() {
    local dir
    dir="$(git config --global --type=path core.hooksPath)" || return 0
    # The global hook can be this one, or can call the hook of the repository.
    [ -z "${WOB_GLOBAL_HOOK:-}" ] || exit 0
    [ ! -x "$dir/$1" ] || WOB_GLOBAL_HOOK=1 "$dir/$1" "${@:2}"
}
