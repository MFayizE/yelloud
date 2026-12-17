# Code signing policy

**Releases are not signed with a Windows certificate yet.** Until they are, Windows warns about an unknown publisher when you install Yelloud.

What already holds for every release:

- It is built by [GitHub Actions](https://github.com/MFayizE/yelloud/actions/workflows/release.yml) from the public source code, never on somebody's own PC.
- It carries a signature of its own, which Yelloud checks before it installs an update. A changed file is refused.
- Only the maintainer can start a release.

## Who does what

| Role | Who |
| --- | --- |
| Committer, reviewer of all pull requests | [MFayizE](https://github.com/MFayizE) |
| Approver of releases | [MFayizE](https://github.com/MFayizE) |

## Privacy

See the [privacy policy](privacy.md).
