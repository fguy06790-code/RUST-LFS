# shellcheck shell=bash
# Seal Linux interactive shell shortcuts (sourced from /etc/bash.bashrc).
# Only plain interactive use is affected: scripts never see these functions.
#   help                 -> seal-help (bash's own help still works: help <builtin>)
#   install <app>...     -> seal-store install, unless it looks like coreutils `install`
#   remove / search / update / upgrade -> seal-store

case $- in *i*) ;; *) return 0 2>/dev/null ;; esac

help() {
    if [ $# -eq 0 ]; then seal-help; else builtin help "$@" 2>/dev/null || seal-help "$@"; fi
}

install() {
    # coreutils install always has an option or an existing source file; an app name has neither.
    _seal_files=0
    for _a in "$@"; do
        case "$_a" in -*) _seal_files=1 ;; esac
        [ -e "$_a" ] && _seal_files=1
    done
    if [ $# -gt 0 ] && [ "$_seal_files" = 0 ] && command -v seal-store >/dev/null 2>&1; then
        seal-store install "$@"
    else
        command install "$@"
    fi
}

remove()  { seal-store remove "$@"; }
search()  { seal-store search "$@"; }
update()  { seal-store update "$@"; }
upgrade() { seal-store update "$@"; }
