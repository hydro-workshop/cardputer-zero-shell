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
                if [ -x /usr/local/bin/cardputer-zero-user-update ]; then
                    CARDPUTER_UI_TTY1_SESSION=1 PATH=/usr/bin:/usr/sbin /usr/local/bin/cardputer-zero-user-update launch-shell && cz_ui_code=0 || cz_ui_code=$?
                else
                    CARDPUTER_UI_TTY1_SESSION=1 PATH=/usr/bin:/usr/sbin /usr/local/bin/cardputer-zero-ui && cz_ui_code=0 || cz_ui_code=$?
                fi
                if [ "$cz_ui_code" -eq 0 ]; then
                    :
                elif [ "$cz_ui_code" -eq 75 ] && cardputer_ui_managed_login; then
                    exit 0
                fi
                unset cz_ui_code
            else
                /usr/local/bin/cardputer-zero-ui
            fi
        fi
        ;;
esac
unset -f cardputer_ui_on_tty1 cardputer_ui_managed_login
