#!/bin/bash
# Builds EKCAD on this Mac, signs it, has Apple notarize it, and publishes it on GitHub.
# GitHub builds the installer for Windows at the same time. That one is not signed.
#
#   scripts/release.sh               release the version set in the project
#   scripts/release.sh --try         only build and sign, to test; publishes nothing
#   scripts/release.sh --skip-tests  leave out the tests
#   scripts/release.sh --mac-only    leave out Windows
#   scripts/release.sh --check       show whether signing is set up
#
# Before a release: set the new version, commit, and push. The script makes the tag.
# A version with a dash, such as 1.3.0-rc-1, becomes a pre-release.

set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# --- This project. The rest of the script is the same in all EKLab Tauri projects ---
app='EKCAD'
file=EKCAD # start of the disk image's name
tag_prefix=''
target=target
archs=(aarch64)
tauri=(npx tauri)
macos='14' # oldest macOS it runs on, for the release notes
windows=release.yml # the workflow that builds for Windows, or empty
install() { npm ci && npm --prefix ui ci; }
run_tests() { cargo test --release --locked --workspace --no-fail-fast && python3 scripts/licenses.py --check; }

# --- Options ---
profile=eklab-notary # the name under which the Keychain keeps the login for Apple's notary service

die() { echo "Error: $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }
usage() { sed -n '2,/^$/s/^# \{0,1\}//p' scripts/release.sh; }

try=0 tests=1 check=0
for arg in "$@"; do
  case $arg in
    --try) try=1 ;;
    --skip-tests) tests=0 ;;
    --check) check=1 ;;
    --mac-only) windows='' ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown option $arg" ;;
  esac
done

# --- Signing setup ---
find_identity() { # $1: kind of certificate. Prints its fingerprint, the first if there are several
  security find-identity -v -p codesigning | awk -v kind="\"$1: " 'index($0, kind) { print $2; exit }'
}
notary_ready() { xcrun notarytool history --keychain-profile "$profile" > /dev/null 2>&1; }

developer_id=$(find_identity 'Developer ID Application')
if [[ $check -eq 1 ]]; then
  ok=0
  if [[ -n $developer_id ]]; then
    echo "OK       $(security find-identity -v -p codesigning | grep "$developer_id" | cut -d'"' -f2)"
  else
    echo 'MISSING  a "Developer ID Application" certificate with its private key'; ok=1
  fi
  if notary_ready; then echo "OK       login for Apple's notary service"
  else echo "MISSING  login for Apple's notary service (Keychain profile \"$profile\"), or no internet"; ok=1; fi
  if gh auth status > /dev/null 2>&1; then echo "OK       GitHub login"; else echo "MISSING  GitHub login: gh auth login"; ok=1; fi
  exit $ok
fi

export APPLE_SIGNING_IDENTITY=$developer_id
if [[ $try -eq 1 && -z $developer_id ]]; then
  APPLE_SIGNING_IDENTITY=$(find_identity 'Apple Development')
  [[ -n $APPLE_SIGNING_IDENTITY ]] || die "no certificate to sign with"
  echo "No Developer ID yet: signing with your Apple Development certificate. Good for a test only."
fi
[[ -n $APPLE_SIGNING_IDENTITY ]] || die 'no "Developer ID Application" certificate. See scripts/release.sh --check'
# The script notarizes by itself, so that the disk image gets its ticket too. Keep Tauri from doing it.
unset APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID APPLE_API_ISSUER APPLE_API_KEY APPLE_API_KEY_PATH APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD
export RUSTUP_TOOLCHAIN=stable-aarch64-apple-darwin
[[ $(uname -m) == arm64 ]] || die "this needs a Mac with Apple Silicon"

version=$(jq -r .version src-tauri/tauri.conf.json)
[[ $version == *.json ]] && version=$(jq -r .version "src-tauri/$version")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || die "unexpected version: $version"
tag=$tag_prefix$version
[[ $try -eq 0 ]] || archs=(aarch64) # a test needs no Intel build
for arch in "${archs[@]}"; do
  rustup target list --installed --toolchain "$RUSTUP_TOOLCHAIN" | grep -qx "$arch-apple-darwin" ||
    die "missing Rust target. Run: rustup target add $arch-apple-darwin --toolchain $RUSTUP_TOOLCHAIN"
done

if [[ $try -eq 0 ]]; then
  step "Checking that $app $version can be released"
  notary_ready || die "cannot log in to Apple's notary service. See scripts/release.sh --check"
  gh auth status > /dev/null 2>&1 || die "not logged in to GitHub. Run: gh auth login"
  [[ -z $(git status --porcelain) ]] || die "$app has changes that are not committed"
  git fetch --quiet --tags origin
  [[ -n $(git branch --remotes --contains HEAD) ]] || die "push your commits first"
  commit=$(git rev-parse HEAD)
  if [[ -n $windows ]]; then
    branch=$(git symbolic-ref --quiet --short HEAD) || die "switch to a branch first, so that GitHub can build it for Windows"
    [[ $(git rev-parse -q --verify "refs/remotes/origin/$branch") == "$commit" ]] || die "push the branch $branch first"
  fi
  # Earlier tags leave out a last ".0", such as v1.2 for 1.2.0
  for t in "$tag" "${tag%.0}"; do
    ! gh release view "$t" > /dev/null 2>&1 || die "version $version is already released as $t. Set a new version first"
    if git rev-parse -q --verify "refs/tags/$t" > /dev/null; then
      [[ $(git rev-parse "$t^{commit}") == "$commit" ]] || die "tag $t exists on another commit"
    fi
  done
fi

out=$PWD/$target/release-files/$version
rm -rf "$out"
mkdir -p "$out"
work=$(mktemp -d)
run='' # the build for Windows, while it is not finished
leave() {
  rm -rf "$work"
  [[ -z $run ]] || gh run cancel "$run" > /dev/null 2>&1 || true
}
trap leave EXIT

notarize() { # $1: zip or disk image
  local answer id
  answer=$(xcrun notarytool submit "$1" --keychain-profile "$profile" --wait --output-format json) || true
  if [[ $(jq -r .status <<< "$answer" 2> /dev/null) != Accepted ]]; then
    echo "$answer" >&2
    id=$(jq -r '.id // empty' <<< "$answer" 2> /dev/null) || true
    [[ -z $id ]] || xcrun notarytool log "$id" --keychain-profile "$profile" >&2 || true
    die "Apple did not accept ${1##*/}"
  fi
}

# Apple refuses an app if one program inside it lacks our signature, the hardened runtime or a timestamp.
check_signatures() { # $1: app
  local program info team bad=0
  codesign --verify --deep --strict "$1"
  team=$(codesign -dvv "$1" 2>&1 | sed -n 's/^TeamIdentifier=//p')
  while IFS= read -r -d '' program; do
    file -b "$program" | grep -q Mach-O || continue
    info=$(codesign -dvv "$program" 2>&1) || true
    if ! grep -qx "TeamIdentifier=$team" <<< "$info" || ! grep -q '^Timestamp=' <<< "$info" ||
       ! grep -q 'flags=.*runtime' <<< "$info"; then
      echo "Not signed as needed: ${program#"$1"/}" >&2; bad=1
    fi
    if codesign -d --entitlements - --xml "$program" 2> /dev/null | grep -q get-task-allow; then
      echo "Open to debuggers, which Apple refuses: ${program#"$1"/}" >&2; bad=1
    fi
  done < <(find "$1" -type f -print0)
  [[ $bad -eq 0 ]] || die "signature check failed"
}

start_windows() {
  local id="$RANDOM$RANDOM" tries
  gh workflow run "$windows" --ref "$branch" -f system=windows -f commit="$commit" -f id="$id" > /dev/null
  for ((tries = 0; tries < 30; tries++)); do
    sleep 2
    run=$(gh run list --workflow "$windows" --event workflow_dispatch --limit 20 --json databaseId,displayTitle \
      --jq "[.[] | select(.displayTitle | endswith(\" $id\"))][0].databaseId // empty") || run=''
    [[ -z $run ]] || return 0
  done
  die "the build for Windows was not found. If it still runs, stop it with: gh run cancel"
}

finish_windows() {
  local state
  # An answer can fail to come now and then. That says nothing about the build.
  until state=$(gh run view "$run" --json status,conclusion --jq 'select(.status == "completed").conclusion') && [[ -n $state ]]; do sleep 30; done
  [[ $state == success ]] || die "the build for Windows failed, so nothing was published. See: gh run view $run --log-failed"
  gh run download "$run" --name windows --dir "$work/windows"
  run=''
  (cd "$work/windows" && shasum -a 256 --check --quiet ./*.sha256) || die "the installer for Windows arrived damaged"
  mv "$work/windows"/* "$out/"
}

if [[ $try -eq 0 && -n $windows ]]; then step "Starting the build for Windows on GitHub"; start_windows; fi
if [[ $try -eq 0 ]]; then step "Installing packages"; install; fi
if [[ $tests -eq 1 ]]; then step "Testing"; run_tests; fi

for arch in "${archs[@]}"; do
  step "Building and signing $app $version for $arch"
  options=() folder=$target/release label=arm64
  if [[ $arch != aarch64 ]]; then
    options=(--target "$arch-apple-darwin") folder=$target/$arch-apple-darwin/release label=x64
  fi
  bundle="$folder/bundle/macos/$app.app"
  rm -rf "$bundle"
  "${tauri[@]}" build --bundles app ${options[@]+"${options[@]}"} -- --locked
  # Tauri may leave out the timestamp that Apple wants, so sign the finished app once more
  codesign --force --options runtime --timestamp --preserve-metadata=identifier,entitlements \
    --sign "$APPLE_SIGNING_IDENTITY" "$bundle"
  check_signatures "$bundle"

  if [[ $try -eq 0 ]]; then
    step "Notarizing the app (usually takes a few minutes)"
    ditto -c -k --keepParent "$bundle" "$work/$file-$label.zip"
    notarize "$work/$file-$label.zip"
    xcrun stapler staple "$bundle"
  fi

  step "Making the disk image"
  dmg=$out/$file-$version-mac-$label.dmg
  mkdir "$work/$label"
  ditto "$bundle" "$work/$label/$app.app"
  ln -s /Applications "$work/$label/Applications"
  hdiutil create -quiet -volname "$app" -srcfolder "$work/$label" -fs HFS+ -format UDZO "$dmg"
  codesign --sign "$APPLE_SIGNING_IDENTITY" --timestamp "$dmg"
  if [[ $try -eq 0 ]]; then
    notarize "$dmg"
    xcrun stapler staple "$dmg"
    spctl --assess --type execute "$bundle"
    spctl --assess --type open --context context:primary-signature "$dmg"
  fi
  (cd "$out" && shasum -a 256 "${dmg##*/}" > "${dmg##*/}.sha256")
done

if [[ $try -eq 1 ]]; then
  step "Test build done. Nothing was notarized or published"
  ls -lh "$out"
  exit 0
fi

if [[ -n $windows ]]; then step "Waiting for the build for Windows"; finish_windows; fi

step "Publishing $tag"
[[ -z $(git status --porcelain) && $(git rev-parse HEAD) == "$commit" ]] ||
  die "the project changed during the build, so nothing was published. The files are in $out"
{
  if [[ ${#archs[@]} -gt 1 ]]; then echo 'Use the `arm64` file for Apple Silicon and the `x64` file for Intel Macs.'
  else echo "For Macs with Apple Silicon${macos:+ and macOS $macos or later}."; fi
  echo
  echo "Open the disk image and drag $app to Applications. The app is signed and notarized by Apple."
  if [[ -n $windows ]]; then
    echo
    echo "For Windows 10 or 11 on a 64-bit Intel or AMD PC, run the \`windows-x64-setup.exe\` file. It is not signed, so Windows warns first: choose \"More info\", then \"Run anyway\"."
  fi
} > "$work/notes.md"
git rev-parse -q --verify "refs/tags/$tag" > /dev/null || git tag "$tag" "$commit"
git push origin "refs/tags/$tag"
kind=()
[[ $version != *-* ]] || kind=(--prerelease --latest=false)
gh release create "$tag" "$out"/* ${kind[@]+"${kind[@]}"} --verify-tag --title "$app $version" \
  --notes-file "$work/notes.md" --generate-notes
