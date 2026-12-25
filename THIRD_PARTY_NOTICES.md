# Third-party notices

Takt's project-original code is offered under the [MIT license](LICENSE). Third-party components retain their own copyright and license terms. This inventory is based on the exact Build 23 release (source commit `3e9d367d95fadbe18f294b1fe82c1dc511c6b2d7`), its locked manifests and official packages. It accompanies the **existing**, unchanged Windows and Android assets. It is not a claim that every dependency was compiled into every target.

The complete collected license texts and notices are in [LICENSES/THIRD_PARTY_LICENSES.txt](LICENSES/THIRD_PARTY_LICENSES.txt). The exact Rust standard-library copyright inventory is provided separately as [Rust COPYRIGHT-library.html](LICENSES/Rust-COPYRIGHT-library.html).

## Windows and relay

The release workflow log identifies Rust 1.100.1, x86_64-pc-windows-msvc. The Rust toolchain's official distribution, including its standard-library inventory, is dual MIT/Apache-2.0 except where otherwise noted; see the unmodified [generated copyright inventory](LICENSES/Rust-COPYRIGHT-library.html). Windows and its system APIs/runtime retain their original terms and are not relicensed as Takt.

The following are the registry packages from the locked Rust dependency graph. For dual/multiple-licensed packages, the indicated original license options remain available; redistribution under the compatible MIT alternative is intended where the dependency offers that choice. The exact package license files and copyright notices are reproduced in the collected text. Their package sources are at https://crates.io/.

| Package and locked version | Declared license | Scope |
| --- | --- | --- |
| block-buffer 0.10.4 | MIT OR Apache-2.0 | Built for Windows |
| cfg-if 1.0.5 | MIT OR Apache-2.0 | Built for Windows |
| cpufeatures 0.2.17 | MIT OR Apache-2.0 | Built for Windows |
| crypto-common 0.1.7 | MIT OR Apache-2.0 | Built for Windows |
| digest 0.10.7 | MIT OR Apache-2.0 | Built for Windows |
| generic-array 0.14.7 | MIT | Built for Windows |
| getrandom 0.3.4 | MIT OR Apache-2.0 | Built for Windows |
| hmac 0.12.1 | MIT OR Apache-2.0 | Built for Windows |
| sha2 0.10.9 | MIT OR Apache-2.0 | Built for Windows |
| subtle 2.6.1 | BSD-3-Clause | Built for Windows |
| typenum 1.20.1 | MIT OR Apache-2.0 | Built for Windows |
| version_check 0.9.5 | MIT OR Apache-2.0 | Build-time support |
| libc 0.2.192 | MIT OR Apache-2.0 | Other target in lockfile |
| r-efi 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | UEFI target in lockfile; see upstream AUTHORS |
| wasip2 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | WASI target in lockfile |
| wit-bindgen 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | WASI target in lockfile |

"Built" is supported by the Build 23 job log; it does not guarantee that every symbol remains after link-time optimization. Rust standard library and linked components have their own exact release copyright inventory, separate from Cargo.lock.

## Android

The application uses the following pinned Maven dependencies and their transitive runtime/compile libraries; source and POM coordinates are available from [Maven Central](https://repo.maven.apache.org/maven2/). All of the below declare Apache-2.0, subject to their separately noticed incorporated materials.

- `com.squareup.okhttp3:okhttp:4.12.1` — OkHttp Authors, Square, Inc., Android Open Source Project, Twitter, Inc.; [exact upstream release](https://github.com/square/okhttp/tree/parent-4.12.1).
- `com.squareup.okio:okio:3.6.0` and `com.squareup.okio:okio-jvm:3.6.0` — Square, Inc. and contributors; [exact upstream release](https://github.com/square/okio/tree/parent-3.6.0).
- `org.jetbrains.kotlin:kotlin-stdlib:1.9.10`, `kotlin-stdlib-common:1.9.10`, `kotlin-stdlib-jdk7:1.9.10`, and `kotlin-stdlib-jdk8:1.9.10` — JetBrains s.r.o. and Kotlin Programming Language contributors (2010–2023); [Kotlin 1.9.10 license inventory](https://github.com/JetBrains/kotlin/blob/v1.9.10/license/README.md).
- `org.jetbrains:annotations:13.0` — JetBrains s.r.o. (2000–2013) and Sascha Weinreuter (2006); [exact Maven sources](https://repo.maven.apache.org/maven2/org/jetbrains/annotations/13.0/).

Additional notices in Kotlin's standard library include GWT (Google Inc., 2007–2008, Apache-2.0), Guava (The Guava Authors, 2011, Apache-2.0) and implementations derived from Boost special math functions (Eric Ford & Hubert Holin, 2001, Boost Software License 1.0). Their original license texts are included. The full tagged Kotlin inventory identifies further target-specific and tooling components; this application does not distribute the Kotlin compiler or Gradle toolchain.

### OkHttp Public Suffix List

OkHttp's bundled `okhttp3/internal/publicsuffix/publicsuffixes.gz` is compiled from the Public Suffix List and carries a Mozilla Public License 2.0 notice. We include the original package NOTICE and full MPL-2.0 in the collected text.

The corresponding **source-form Public Suffix List** from the exact upstream OkHttp release is provided here unchanged: [public_suffix_list.dat](LICENSES/OkHttp-public_suffix_list.dat). The upstream tagged [source](https://github.com/square/okhttp/blob/parent-4.12.1/okhttp/src/test/resources/okhttp3/internal/publicsuffix/public_suffix_list.dat), [generator](https://github.com/square/okhttp/blob/parent-4.12.1/okhttp/src/test/java/okhttp3/internal/publicsuffix/PublicSuffixListGenerator.java) and [compiled resource](https://github.com/square/okhttp/blob/parent-4.12.1/okhttp/src/main/resources/okhttp3/internal/publicsuffix/publicsuffixes.gz) are also available. This data remains MPL-2.0; the MIT license for Takt does not apply to it.

### Android test-only components

- `junit:junit:4.13.2`: Eclipse Public License 1.0, original package license reproduced.
- `org.hamcrest:hamcrest-core:1.3`: BSD-style license, original package text reproduced; JUnit test dependency.
- `org.json:json:20250517`: public domain, exact upstream license declaration reproduced.

These are test dependencies, not application runtime dependencies. The build uses JDK 17, Gradle 8.9, Android Gradle Plugin 8.7.3 and the Android SDK 35 under their own terms; those standalone tools are not distributed as part of Takt.

## Accounts service and web

`ws` 8.23.4 is the only direct locked npm dependency, under MIT. Its exact installed package license and copyright notices are reproduced. Node.js 24.15+ and its built-in runtime components (including SQLite) are installed separately by the operator; they are not distributed with the client release. Consult the [Node.js license and notices](https://github.com/nodejs/node/blob/main/LICENSE) for the exact installed version. Browser and system APIs remain governed by their respective terms.

## Redistribution

Keep these notices, the original third-party terms and the project LICENSE with any redistribution of Build 23. The existing unsigned Windows EXE and preview-signed Android APK are not modified or re-signed by adding the legal-document bundle. No license is granted for other people's personal data, credentials, invitation codes or third-party trademarks.
