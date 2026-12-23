# Security

## Reporting a vulnerability

Please report security problems privately, not in a public issue: use
**Report a vulnerability** on the repository's
[Security tab](https://github.com/wascawy/wascawy/security). Only the
maintainers see the report.

Wascawy is a personal project, so this is best effort: expect a first
reply within a couple of weeks. Please give us a reasonable time to
release a fix before disclosing the problem publicly.

## What counts

Wascawy works offline and opens files from disk. The most likely
problems are files that crash it or worse: a damaged or crafted `.art`
file or imported image that causes a crash, a hang, runaway memory use,
or memory corruption. Problems in the release builds and the way they
are signed and published count too.

## Supported versions

Fixes go into the next release; there are no backports while Wascawy is
in alpha. Please check the latest release before reporting.
