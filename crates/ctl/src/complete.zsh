#compdef usrdeckctl
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2

# Completions of usrdeckctl for zsh. They ask the program, so they never get old.

_usrdeckctl() {
    local -a found names others
    found=("${(@f)$(
        _CLAP_IFS=$'\n' _CLAP_COMPLETE_INDEX=$((CURRENT - 1)) USRDECKCTL_COMPLETE=zsh \
            usrdeckctl -- "${(@Q)words}" 2>/dev/null
    )}")
    local entry
    for entry in $found; do
        # After name= comes the value, without a space.
        if [[ ${entry%%:*} == *= ]]; then
            names+=("$entry")
        else
            others+=("$entry")
        fi
    done
    [[ -n $names ]] && _describe -V 'settings' names -S ''
    [[ -n $others ]] && _describe -V 'values' others
}

if [[ $zsh_eval_context[-1] == loadautofunc ]]; then
    _usrdeckctl "$@"
else
    compdef _usrdeckctl usrdeckctl
fi
