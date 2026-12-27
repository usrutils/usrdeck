# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2

# Completions of usrdeckctl for bash. They ask the program, so they never get old.

_usrdeckctl() {
    # bash splits name=value at the = and icon:name at the colon. Put such words together again.
    local -a words=()
    local word index=0 at glue=
    for at in "${!COMP_WORDS[@]}"; do
        ((at > COMP_CWORD)) && break
        word=${COMP_WORDS[at]}
        if [[ ${#words[@]} -gt 1 && ( -n $glue || $word == [=:]* ) ]]; then
            index=$((${#words[@]} - 1))
            words[index]+=$word
        else
            words+=("$word")
        fi
        glue=
        [[ $word == *[=:] ]] && glue=1
    done
    index=$((${#words[@]} - 1))
    # Quotes are for bash, not for the program.
    words=("${words[@]//[\\\'\"]/}")
    # Only this much of the last word is replaced.
    local own=${2//[\\\'\"]/}
    local before=${words[index]%"$own"}

    local -a found=()
    mapfile -t found < <(
        _CLAP_IFS=$'\n' _CLAP_COMPLETE_INDEX=$index _CLAP_COMPLETE_COMP_TYPE=$COMP_TYPE \
            _CLAP_COMPLETE_SPACE=true USRDECKCTL_COMPLETE=bash usrdeckctl -- "${words[@]}" 2>/dev/null
    )
    COMPREPLY=()
    for word in "${found[@]}"; do
        [[ -n $word ]] || continue
        word=${word#"$before"}
        # In open quotes the word stays as it is.
        [[ $2 == [\'\"]* ]] || printf -v word %q "$word"
        COMPREPLY+=("${word//\\=/=}")
    done
    [[ ${COMPREPLY-} == *= ]] && compopt -o nospace 2>/dev/null
}
complete -o bashdefault -F _usrdeckctl usrdeckctl
