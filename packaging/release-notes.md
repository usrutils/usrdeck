<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

<!-- Write here what is new. -->

## Download

| Processor | Debian, Ubuntu | Fedora | Other systems |
|---|---|---|---|
| x86_64 | [.deb](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-x86_64.deb) | [.rpm](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-x86_64.rpm) | [.tar.gz](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-x86_64.tar.gz) |
| aarch64 | [.deb](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-aarch64.deb) | [.rpm](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-aarch64.rpm) | [.tar.gz](https://github.com/usrutils/usrdeck/releases/download/@VERSION@/usrdeck-@VERSION@-linux-aarch64.tar.gz) |

This installs the `.tar.gz` for your user:

```sh
curl -fsSL https://github.com/usrutils/usrdeck/raw/main/packaging/install.sh | sh
```

usrdeck needs glibc 2.39 or newer (Ubuntu 24.04, Debian 13, Fedora 40). [What to do after installing](https://deck.usrutils.org/guide/install/).

`SHA256SUMS` has the checksum of every file. [What the letters in the version mean](https://github.com/usrutils/usrdeck/blob/main/docs/versions.md).

usrdeck is an independent project. It is not made, approved or supported by the makers of the devices it works with.
