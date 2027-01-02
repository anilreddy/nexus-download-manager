# NEXUS beta releases — inventory and retirement record

Written before anything was deleted, on 2026-12-30, from the GitHub API (`/releases?per_page=100`,
`/tags?per_page=100`). The NEXUS identity is retired: BloodFlow is the product, the Rust
implementation is archived (`../../LEGACY-RUST.md`), and no build is published under the old name.

## Releases found: 2, both pre-releases, both NEXUS-branded

| Release | Tag | ID | Published | Assets |
| --- | --- | --- | --- | --- |
| `NEXUS v0.5.0-beta.2` | `v0.5.0-beta.2` | 502650448 | 2026-12-29T16:08:01Z | 11 |
| `NEXUS Download Manager v0.1.0-beta.1` | `v0.1.0-beta.1` | 501004336 | 2026-12-28T14:38:03Z | 8 |

### `v0.5.0-beta.2` — 11 assets, target commit `4910e8f`

| Asset ID | Name | Bytes | Downloads |
| --- | --- | --- | --- |
| 966073684 | `NEXUS-v0.5.0-beta.2-linux-x64.AppImage` | 22,591,992 | 1 |
| 966073664 | `NEXUS-v0.5.0-beta.2-linux-x64.deb` | 17,550,908 | 2 |
| 966073672 | `NEXUS-v0.5.0-beta.2-linux-x64.rpm` | 23,635,493 | 1 |
| 966073673 | `NEXUS-v0.5.0-beta.2-linux-x64.tar.gz` | 23,894,901 | 1 |
| 966073679 | `NEXUS-v0.5.0-beta.2-macos-arm64.dmg` | 17,215,624 | 1 |
| 966073850 | `NEXUS-v0.5.0-beta.2-macos-arm64.zip` | 15,855,128 | 1 |
| 966073859 | `NEXUS-v0.5.0-beta.2-macos-x64.dmg` | 18,579,642 | 2 |
| 966073873 | `NEXUS-v0.5.0-beta.2-macos-x64.zip` | 17,003,843 | 1 |
| 966073991 | `NEXUS-v0.5.0-beta.2-windows-x64-portable.zip` | 16,455,541 | 1 |
| 966074037 | `NEXUS-v0.5.0-beta.2-windows-x64-setup.exe` | 12,730,333 | 4 |
| 966074097 | `SHA256SUMS.txt` | 1,031 | 1 |

### `v0.1.0-beta.1` — 8 assets, target commit `a0fb763`

| Asset ID | Name | Bytes | Downloads |
| --- | --- | --- | --- |
| 959824896 | `NEXUS-v0.1.0-beta.1-linux-x64.AppImage` | 22,026,744 | 1 |
| 959824899 | `NEXUS-v0.1.0-beta.1-linux-x64.deb` | 17,108,070 | 1 |
| 959824889 | `NEXUS-v0.1.0-beta.1-linux-x64.tar.gz` | 23,275,083 | 1 |
| 959824894 | `NEXUS-v0.1.0-beta.1-macos-arm64.dmg` | 16,045,175 | 2 |
| 959824891 | `NEXUS-v0.1.0-beta.1-macos-arm64.zip` | 14,734,576 | 1 |
| 959824895 | `NEXUS-v0.1.0-beta.1-windows-x64-portable.zip` | 15,687,011 | 3 |
| 959824892 | `NEXUS-v0.1.0-beta.1-windows-x64-setup.exe` | 12,117,835 | 1 |
| 959824901 | `SHA256SUMS.txt` | 731 | 1 |

No drafts, no other releases, no release in a channel other than pre-release. 19 assets in total,
373 MB. `SHA256SUMS.txt` in each release is about the assets beside it; both were signed with the
`NEXUS_UPDATE_*` key the packaging scripts expect.

## Tags found: 2 — retained

| Tag | Points at | Decision |
| --- | --- | --- |
| `v0.5.0-beta.2` | commit `4910e8f` | **Keep.** The tag is the source anchor for that beta; deleting the release does not need it gone, and the tag is history, not a download. |
| `v0.1.0-beta.1` | commit `55e4e0f` | **Keep.** Same reason. The tag and the release's `target_commitish` differ (`55e4e0f` vs `a0fb763`); the tag is the ref that was published. |

A tag with no release behind it still resolves to its commit and still appears under **Tags**; it no
longer advertises a download. If they should be removed later, that is `gh api -X DELETE
repos/anilreddy/nexus-download-manager/git/refs/tags/<tag>` — a tag-ref deletion that leaves every
commit, branch and pull request untouched. Not done here: the instruction was to review the tags
separately, and reviewing them found no reason to destroy the only refs that name the betas.

## What is removed, and what is not

Removed: the two release records and the 19 assets listed above. After deletion, GitHub removes the
asset blobs, the release bodies and the release-triggered download links; the *tag pages* remain and
show an empty release.

Not removed: any commit (`4910e8f`, `55e4e0f`, `a0fb763` and everything around them), any branch, any
pull request or its discussion, the tags above, the Rust source tree, or the documentation that
records how the beta was built — which is archived under this directory, not deleted.

## Confirmation

Filled in after the API calls, from the API, not from this document's intentions:

Deleted on 2026-12-30 with `DELETE /repos/anilreddy/nexus-download-manager/releases/{id}`, both
returning **204 No Content**:

| Call | Result |
| --- | --- |
| `DELETE /releases/502650448` (`v0.5.0-beta.2`) | 204 |
| `DELETE /releases/501004336` (`v0.1.0-beta.1`) | 204 |

Read back afterwards, from the API:

| Check | Result |
| --- | --- |
| `GET /releases?per_page=100` | `[]` — zero releases, draft or published |
| `GET /releases/tags/v0.5.0-beta.2` | 404 Not Found |
| `GET /releases/assets/966074037` (`…-windows-x64-setup.exe`) | 404 |
| `GET /releases/assets/959824892` (`…-windows-x64-setup.exe`) | 404 |
| `GET /releases/assets/966073684` (`…-linux-x64.AppImage`) | 404 |
| `GET /tags` | `v0.5.0-beta.2 → 4910e8f`, `v0.1.0-beta.1 → 55e4e0f` — both retained |
| `GET /commits/4910e8f`, `/55e4e0f`, `/a0fb763` | all resolve to their merge commits |

The release records and all 19 assets are gone; the tags, commits, branches and pull requests are
not. Every asset download URL that pointed at a `NEXUS-*` beta now returns 404, which is the only
sense in which "deleted" is claimed here.
