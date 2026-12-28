# Started by the terminal of the IDE: bash reads this in place of the files of a login shell,
# which come first here.
if [ -r /etc/profile ]; then . /etc/profile; fi
for __devforge_file in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do
  if [ -r "$__devforge_file" ]; then
    . "$__devforge_file"
    break
  fi
done
unset __devforge_file

__devforge_number() {
  local line
  line=$(HISTTIMEFORMAT='' builtin history 1)
  line=${line#"${line%%[0-9]*}"}
  builtin printf '%s' "${line%%[!0-9]*}"
}
# Before a prompt: how the last command ended, the folder, and that a prompt begins. Bash
# before 4.4 cannot say that a command begins; a new line of the history tells that one ran.
__devforge_prompt() {
  local code=$? now
  now=$(__devforge_number)
  if [ "$now" != "${__devforge_last-}" ]; then
    builtin printf '\e]133;C\a\e]133;D;%s\a' "$code"
    __devforge_last=$now
  fi
  builtin printf '\e]7;file://%s\a\e]133;A\a' "${PWD//\%/%25}"
  return "$code"
}
__devforge_last=$(__devforge_number)
PROMPT_COMMAND="__devforge_prompt${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
