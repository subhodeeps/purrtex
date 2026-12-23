# Type LaTeX at the zsh prompt and press Enter to see it typeset:
#   $E = mc^2$            inline style
#   $$\int_0^1 x\,dx$$    display style
# zsh would expand $E as a variable, so such a line is caught before it reads it.

_purrtex_enter() {
  if [[ $BUFFER =~ '^[[:space:]]*\$.*[^$[:space:]].*\$[[:space:]]*$' ]] && (( $+commands[purrtex] )); then
    # keep it in the history as typed, unless it starts with a space
    [[ -o hist_ignore_space && $BUFFER == " "* ]] || print -rs -- "$BUFFER"
    _purrtex_text=$BUFFER
    PREDISPLAY=$BUFFER BUFFER=    # still shown, but zsh runs an empty line
  fi
  zle accept-line
}

_purrtex_draw() {
  [[ -n $_purrtex_text ]] || return 0
  purrtex <<< "$_purrtex_text"
  unset _purrtex_text
}

zle -N _purrtex_enter
bindkey '^M' _purrtex_enter
autoload -Uz add-zsh-hook
add-zsh-hook precmd _purrtex_draw
