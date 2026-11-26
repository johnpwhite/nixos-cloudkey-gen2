# Security

- The test probe image (`lib.mkTestBootimg`) is for a trusted LAN only: it
  runs a root SSH server (key only) and is meant to live for minutes.
- Ubiquiti recovery mode uses telnet with a fixed password; keep the unit on a
  trusted network while it is in recovery mode.
- Backups contain device keys and identifiers; store them encrypted.
- Report security problems in this project through a private GitHub security
  advisory rather than a public issue.
