# v4 signature fixtures

`tiny.apk` (one entry, `hello.txt`, no manifest, not installable) and `tiny.apk.idsig`, produced by Android SDK
build-tools 36.0.0 `apksigner`, so the expected root comes from Google's signer and not from adb2.
The key was a throwaway made for this file and then left out of the repo:

    keytool -genkeypair -keystore k.p12 -storetype PKCS12 -storepass throwaway -alias k \
        -keyalg EC -groupname secp256r1 -dname 'CN=adb2 test fixture' -validity 10000
    apksigner sign --ks k.p12 --ks-pass pass:throwaway --min-sdk-version 30 \
        --v1-signing-enabled false --v4-signing-enabled true --out tiny.apk tiny.zip

The APK is 8269 bytes (3 blocks of 4096), the salt is empty and the tree is one block.
