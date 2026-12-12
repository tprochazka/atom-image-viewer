# jxrlib 1.4.8

C sources and headers from the [mircomir/jxrlib 1.4.8 release](https://github.com/mircomir/jxrlib/tree/aa6e8c51bd4c413ff6c34969dfe67011af4ab38f) at commit aa6e8c51bd4c413ff6c34969dfe67011af4ab38f.
This maintained fork includes fixes for [malformed-file memory bugs](https://bugs.debian.org/cgi-bin/bugreport.cgi?bug=1151921).
The optional JPEG XR codec compiles the library sources listed by the upstream Makefile. Upstream command-line tools and tests are omitted.
The wrapper belongs to ATomImageViewer and lives outside this directory.

The metadata helpers omit redundant legacy SAL annotations that are unavailable with the ANSI headers in current MSVC. The platform header uses standard pointer-sized types so Windows x64 passes the existing pointer-width checks.
The ANSI configuration uses the compiler's existing byte-swap intrinsic on MSVC to avoid defining it twice in optimized builds.
