# Launch the UI in an authenticated, interactive, non-root tty1 login shell.
case $- in
    *i*)
        if [ -t 0 ] && [ -t 1 ] && [ "$(/usr/bin/tty)" = /dev/tty1 ] &&
            [ "$(/usr/bin/id -u)" != 0 ] && [ -z "${SSH_CONNECTION-}" ] &&
            [ -z "${CARDPUTER_UI_SESSION_STARTED-}" ] && [ -x /usr/local/bin/cardputer-zero-ui ]; then
            CARDPUTER_UI_SESSION_STARTED=1
            export CARDPUTER_UI_SESSION_STARTED
            /usr/local/bin/cardputer-zero-ui
        fi
        ;;
esac
