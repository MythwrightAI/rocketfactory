"""Makes one directory source for a build that rebuilds the standard library, with nothing fetched: the standard
library's own vendored crates (shipped in rust-src) beside this workspace's crates from the local registry cache.
cargo's build-std resolves std's dependencies through the workspace's sources, which cannot reach the vendored
ones on their own.   vendor.py <workspace Cargo.lock> <rust-src library dir> <out dir>"""
import glob, json, os, re, shutil, sys

lock, library, out = sys.argv[1:4]
os.makedirs(out, exist_ok=True)
for crate in glob.glob(os.path.join(library, 'vendor', '*')):
    link = os.path.join(out, os.path.basename(crate))
    if not os.path.lexists(link):
        os.symlink(crate, link)
text = open(lock).read()
for name, version, checksum in re.findall(
        r'\[\[package\]\]\nname = "([^"]+)"\nversion = "([^"]+)"\nsource = "registry\+[^"]+"\nchecksum = "([0-9a-f]+)"', text):
    dst = os.path.join(out, f'{name}-{version}')
    if os.path.lexists(dst):
        continue
    src = glob.glob(os.path.expanduser(f'~/.cargo/registry/src/*/{name}-{version}'))
    if not src:
        sys.exit(f'vendor.py: {name} {version} is not in the registry cache')
    shutil.copytree(src[0], dst)
    json.dump({'files': {}, 'package': checksum}, open(os.path.join(dst, '.cargo-checksum.json'), 'w'))
