#!/bin/sh
set -eu
version=${1:?version}
hash=$(openssl dgst -sha256 -r casona.tar.gz)
cat <<EOF
Install on a fresh Docker host. See the [prerequisites](https://github.com/mizrael/casona/blob/$version/README.md#install).

License texts, third-party notices and source directions are in \`bundle/LICENSES/\` in the archive and \`~/.local/share/casona/LICENSES/\` after installation.

\`\`\`sh
(set -eu; d=\$(mktemp -d); cd "\$d"; trap 'rm -rf bundle casona.tar.gz; cd /; rmdir "\$d"' EXIT; curl -qfsSL --proto '=https' --proto-redir '=https' -o casona.tar.gz https://github.com/mizrael/casona/releases/download/$version/casona.tar.gz; sum=\$(openssl dgst -sha256 -r casona.tar.gz); [ "\${sum%% *}" = "${hash%% *}" ] || { echo "Invalid Casona download" >&2; exit 1; }; tar -xzf casona.tar.gz; ./bundle/install.sh)
\`\`\`
EOF
