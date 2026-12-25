"""Optional offline-after-setup Android JVM / real Accounts WSS smoke. No handset needed."""
import hashlib
import os
from pathlib import Path
import secrets
import sys
import shutil
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
JAVA_SRC = ROOT / "android/app/src/main/java/app/takt/mobile"
# Unmodified Maven Central jars from this app's existing runtime/test dependency graph.
DEPS = {
    ("com.squareup.okhttp3", "okhttp", "4.12.1"): "86706f20171c58167b4acca46a66a4039d6b7927543b5ed944b7311c3cb52de0",
    ("com.squareup.okio", "okio-jvm", "3.6.0"): "67543f0736fc422ae927ed0e504b98bc5e269fda0d3500579337cb713da28412",
    ("org.jetbrains.kotlin", "kotlin-stdlib", "1.9.10"): "55e989c512b80907799f854309f3bc7782c5b3d13932442d0379d5c472711504",
    ("org.json", "json", "20250517"): "3ea61b2a06e31edf1c91134fe9106b0ebb16628be169f3db75bc7a2b06b45796",
}


def jars():
    cache = Path(os.environ.get("GRADLE_USER_HOME", Path.home() / ".gradle"))
    flat = os.environ.get("TAKT_QA_JARS")
    result = []
    for (group, artifact, version), digest in DEPS.items():
        name = f"{artifact}-{version}.jar"
        matches = [Path(flat) / name] if flat else list(
            (cache / "caches/modules-2/files-2.1" / group / artifact / version).glob("*/" + name)
        )
        for dep in matches:
            if dep.is_file() and hashlib.sha256(dep.read_bytes()).hexdigest() == digest:
                result.append(str(dep.resolve()))
                break
        else:
            raise SystemExit(f"Missing verified {name}. Run the Android unit tests to populate the Gradle cache.")
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or ""
    framework = Path(os.environ.get("TAKT_QA_ANDROID_JAR", Path(sdk) / "platforms/android-35/android.jar"))
    if not framework.is_file():
        raise SystemExit("Set ANDROID_HOME to an installed SDK with Android platform 35.")
    # org.json's real JVM implementation must precede the Android stub on this JVM classpath.
    return os.pathsep.join(result + [str(framework.resolve())])


def run():
    cp = jars()
    if not (ROOT / "accounts/node_modules/ws").is_dir():
        raise SystemExit("Install the combined tree's locked Accounts dependencies first (see README).")
    with tempfile.TemporaryDirectory(prefix="takt-loopback-") as tmp:
        d = Path(tmp)
        classes = d / "classes"
        classes.mkdir()
        compiler = [shutil.which("javac")] if shutil.which("javac") else ["java", "-m", "jdk.compiler/com.sun.tools.javac.Main"]
        sources = [JAVA_SRC / f"{s}.java" for s in ("Api", "AvatarImage", "SocialData", "Protocol", "VoiceWire", "VoiceAudio", "VoiceSession", "VoiceNavigation", "VoiceSettings", "VoiceRoute", "AndroidVoiceDevices", "MediaSession", "VisualImage", "VisualProfile", "DesktopControl")]
        fixture = "AndroidSocialSmoke" if "--social" in sys.argv else "AndroidControlSmoke" if "--control" in sys.argv or "--control-fallback" in sys.argv else "AndroidQualitySmoke" if "--quality" in sys.argv else "AndroidMediaSmoke" if "--media" in sys.argv else "AndroidVoiceSmoke"
        subprocess.run(compiler + ["-source", "17", "-target", "17", "-encoding", "UTF-8",
                       "-cp", cp, "-d", str(classes)] + list(map(str, sources)) + [str(HERE / (fixture+".java"))],
                       check=True, timeout=60)
        env = dict(os.environ, TAKT_SMOKE_STORE_PASS=secrets.token_urlsafe(24))
        server = subprocess.Popen(["node", str(HERE / "fixture.mjs"), str(d)], cwd=ROOT)
        try:
            for _ in range(200):
                if (d / "origin").is_file():
                    break
                if server.poll() is not None:
                    raise SystemExit("The local test server exited before startup.")
                time.sleep(0.05)
            origin = (d / "origin").read_text().strip()
            store = d / "test-only.p12"
            subprocess.run(["keytool", "-importcert", "-noprompt", "-storetype", "PKCS12",
                          "-alias", "loopback", "-file", str(d / "cert.pem"), "-keystore", str(store),
                          "-storepass:env", "TAKT_SMOKE_STORE_PASS"], env=env, check=True, timeout=15)
            # Desktop JDK normally filters Origin; Android's Accounts client explicitly sends it.
            subprocess.run(["java", "-Dsun.net.http.allowRestrictedHeaders=true",
                          "-Djavax.net.ssl.trustStore=" + str(store), "-cp", str(classes) + os.pathsep + cp,
                          "app.takt.mobile."+fixture, origin] + (["fallback"] if "--control-fallback" in sys.argv else []), env=env, check=True, timeout=75)
        finally:
            server.terminate()
            try:
                server.wait(5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--media"], ["--quality"], ["--control"], ["--control-fallback"], ["--social"]):
        raise SystemExit("usage: run.py [--media|--quality|--control|--control-fallback|--social]")
    run()
