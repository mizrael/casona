#!/bin/sh
set -eu
umask 077
if ! timeout 10 docker version > /dev/null 2>&1; then
  echo "Docker socket unreachable; in-app installs are off" >&2
  exec sleep infinity
fi
exec socat -t 720 UNIX-LISTEN:/run/installer/sock,fork,mode=666,unlink-early,max-children=8 EXEC:/usr/local/bin/handler.sh
