#!/bin/bash
# Type-check the Windows engine on Linux (stubs the TLS part of rtmp.rs, which needs a Windows-only dependency set).
rm -rf /tmp/chk2/src && mkdir -p /tmp/chk2/src && cp -r /home/claude/prismcap/engine/src/* /tmp/chk2/src/
python3 - <<'PY'
p='/tmp/chk2/src/win/rtmp.rs'
s=open(p).read()
a=s.index('fn tls_relay(')
b=s.index('impl Publisher {')
s=s[:a]+'pub struct Roots;\nfn tls_relay(_:&str,_:u16,_:Roots)->Result<u16,String>{Err(String::new())}\nfn web_roots()->Roots{Roots}\n'+s[b:]
s=s.replace('roots: rustls::RootCertStore','roots: Roots')
open(p,'w').write(s)
PY
cd /tmp/chk2 && RUSTFLAGS="--cfg windows -A explicit_builtin_cfgs_in_flags -A warnings" cargo check 2>&1 | grep -E "^(error|warning: unused)" -A6 | head -${1:-120}
