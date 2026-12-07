#!/usr/bin/env bash
# Records which tree last passed `make check-fast`, so scripts/hooks/pre-push can
# skip re-running the ~8min gate on a tree that has just passed it (#694).
#
#   begin       first step of check-fast: hash the working tree being checked into
#               a pending file. Hashing at the start, not the end, means an edit
#               made while the gate runs is not credited with the gate's result.
#   commit      last step of check-fast: promote the pending file to the stamp.
#               A failed or interrupted run never reaches it, so it leaves no stamp.
#   matches T   exit 0 only if the stamp names tree T and the current toolchain.
#   tree        print the stamped tree if the stamp names the current toolchain, else
#               exit 1. pre-push diffs it against a pushed tree to skip the gate when
#               only inert paths changed since it passed.
#
# The stamp lives under the git dir (`git rev-parse --git-path`, so worktrees work),
# is never committed, and is per-clone. Its contents: the tree hash, then
# `rustc -Vv` (a toolchain change can break a tree that passed).
#
# The tree hash covers untracked, non-ignored files, which the gate compiled (cargo
# picks up a new tests/*.rs while it is still untracked). It is computed through a
# throwaway index so the real one is never touched. `git write-tree` stores the tree
# object, so `tree` can hand pre-push a diffable tree; nothing references it, so gc can
# eventually prune it, and pre-push then runs the gate.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

stamp="$(git rev-parse --git-path check-fast-passed)"
pending="$(git rev-parse --git-path check-fast-pending)"

working_tree_hash() {
    local idx
    idx="$(mktemp)"
    # Seed from the real index so `git add -A` only rehashes what changed.
    cp "$(git rev-parse --git-path index)" "$idx" 2>/dev/null || rm -f "$idx"
    GIT_INDEX_FILE="$idx" git add -A
    GIT_INDEX_FILE="$idx" git write-tree
    rm -f "$idx"
}

stamp_contents() {
    printf '%s\n' "$1"
    rustc -Vv
}

case "${1:-}" in
    begin)
        rm -f "$stamp"
        stamp_contents "$(working_tree_hash)" > "$pending"
        ;;
    commit)
        [ -f "$pending" ] || { echo "check-fast-stamp: no pending stamp; run 'begin' first" >&2; exit 1; }
        mv "$pending" "$stamp"
        ;;
    matches)
        tree="${2:?usage: check-fast-stamp.sh matches <tree>}"
        [ -f "$stamp" ] || exit 1
        [ "$(cat "$stamp")" = "$(stamp_contents "$tree")" ]
        ;;
    tree)
        [ -f "$stamp" ] || exit 1
        stamped="$(head -n 1 "$stamp")"
        [ "$(cat "$stamp")" = "$(stamp_contents "$stamped")" ] || exit 1
        printf '%s\n' "$stamped"
        ;;
    *)
        echo "usage: check-fast-stamp.sh begin | commit | matches <tree> | tree" >&2
        exit 2
        ;;
esac
