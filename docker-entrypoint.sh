#!/bin/sh
set -eu
umask 077
data=/app/data

if [ -L "$data" ]; then
    echo "Refusing a symbolic link at $data" >&2
    exit 1
fi

if [ "$(id -u)" = 0 ]; then
    mkdir -p "$data"
    # Only touch regular files and directories on the mounted filesystem.
    find "$data" -xdev \( -type d -o -type f \) \
        -exec chown --no-dereference nuntius:nuntius {} + \
        -exec chmod u+rwX,go-rwx {} +
    exec gosu nuntius:nuntius "$0" "$@"
fi

if [ ! -d "$data" ] || [ ! -w "$data" ] || [ ! -x "$data" ]; then
    echo "UID $(id -u) needs a writable data directory at $data" >&2
    exit 1
fi
exec /usr/local/bin/nuntius "$@"
