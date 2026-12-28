# Read by fish in the terminal of the IDE, after the user's configuration.
function __devforge_prompt --on-event fish_prompt
    printf '\e]7;file://%s\a\e]133;A\a' (string replace --all '%' '%25' -- $PWD)
end
function __devforge_preexec --on-event fish_preexec
    printf '\e]133;C\a'
end
function __devforge_postexec --on-event fish_postexec
    printf '\e]133;D;%s\a' $status
end
