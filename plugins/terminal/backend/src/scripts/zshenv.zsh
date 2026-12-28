# Started by the terminal of the IDE: zsh reads this in place of the user's .zshenv, which it
# goes on to, so that everything else is read from where it always is.
if [[ -n "${DEVFORGE_USER_ZDOTDIR-}" ]]; then
  export ZDOTDIR="$DEVFORGE_USER_ZDOTDIR"
else
  unset ZDOTDIR
fi
unset DEVFORGE_USER_ZDOTDIR
if [[ -r "${ZDOTDIR:-$HOME}/.zshenv" ]]; then
  source "${ZDOTDIR:-$HOME}/.zshenv"
fi

if [[ -o interactive ]]; then
  # Before a prompt: how the last command ended, the folder, and that a prompt begins.
  __devforge_precmd() {
    local code=$?
    if [[ -n "${__devforge_ran-}" ]]; then
      builtin printf '\e]133;D;%s\a' "$code"
      __devforge_ran=
    fi
    builtin printf '\e]7;file://%s\a\e]133;A\a' "${PWD//\%/%25}"
  }
  __devforge_preexec() {
    __devforge_ran=1
    builtin printf '\e]133;C\a'
  }
  typeset -ga precmd_functions preexec_functions
  precmd_functions+=(__devforge_precmd)
  preexec_functions+=(__devforge_preexec)
fi
