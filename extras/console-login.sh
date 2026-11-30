# Source from your login shell's profile after choosing the VT and executable.
# Replace tty1 and the checkout path if different. Reserve another VT for recovery.
case $- in
    *i*)
        if [ -t 0 ] && [ -t 1 ] && [ "$(tty)" = /dev/tty1 ] && [ -z "${SSH_CONNECTION-}" ]; then
            cardputer_ui="$HOME/Projects/cardputer-zero-ui/bin/cardputer-zero-ui"
            if [ -z "${CARDPUTER_UI_SESSION_STARTED-}" ] && [ -x "$cardputer_ui" ]; then
                CARDPUTER_UI_SESSION_STARTED=1
                export CARDPUTER_UI_SESSION_STARTED
                if [ "${CARDPUTER_UI_USER_SERVICE-}" = 1 ]; then
                    systemd-run --user --pty --wait --collect --same-dir --property=Type=exec \
                        "--setenv=TERM=${TERM:-linux}" "--setenv=XDG_CONFIG_HOME=${XDG_CONFIG_HOME-}" \
                        "--setenv=XDG_STATE_HOME=${XDG_STATE_HOME-}" -- "$cardputer_ui"
                else
                    "$cardputer_ui"
                fi
            fi
            unset cardputer_ui
        fi
        ;;
esac
