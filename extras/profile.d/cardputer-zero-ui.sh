# Launch the UI in an authenticated, interactive, non-root tty1 login shell.
cardputer_ui_on_tty1() {
    [ -t 0 ] && [ -t 1 ] && [ "$(/usr/bin/tty)" = /dev/tty1 ] &&
        [ "$(/usr/bin/tty <&3)" = /dev/tty1 ] &&
        [ "$(/usr/bin/id -u)" != 0 ] && [ -z "${SSH_CONNECTION-}" ]
} 3<&1

cardputer_ui_managed_login() {
    [ "$0" = -bash ] && [ -n "${BASH_VERSION-}" ] &&
        shopt -q login_shell && cardputer_ui_on_tty1
}

case $- in
    *i*)
        if [ -z "${CARDPUTER_UI_SESSION_STARTED-}" ] && [ -x /usr/local/bin/cardputer-zero-ui ] &&
            cardputer_ui_on_tty1; then
            CARDPUTER_UI_SESSION_STARTED=1
            export CARDPUTER_UI_SESSION_STARTED
            if cardputer_ui_managed_login; then
                if CARDPUTER_UI_TTY1_SESSION=1 PATH=/usr/bin:/usr/sbin /usr/local/bin/cardputer-zero-ui; then
                    :
                elif [ "$?" -eq 75 ] && cardputer_ui_managed_login; then
                    exit 0
                fi
            else
                /usr/local/bin/cardputer-zero-ui
            fi
        fi
        ;;
esac
unset -f cardputer_ui_on_tty1 cardputer_ui_managed_login
