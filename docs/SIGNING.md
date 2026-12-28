# Code Signing and Package Distribution

CI builds produce **unsigned** Windows artifacts:

- `omnimizo-windows-x64` — portable folder (`omnimizo.exe`, `README.md`)
- `omnimizo-<version>-windows-x64.zip` — zipped portable release
- `omnimizo-<version>-windows-x64.msi` — per-user WiX v5 installer (no admin required)
- `omnimizo-<version>-windows-x64.msix` — MSIX package (`runFullTrust`)

Because no signing certificate is bundled in this repository, unsigned binaries and
installers carry important platform caveats:

- **SmartScreen and antivirus heuristics:** Windows SmartScreen may warn on unsigned
  `.exe` and `.msi` files. The embedded in-process helper DLL (`omnimizo_helper.dll`)
  can also trigger stricter heuristics when unsigned.
- **MSIX requires a signature before Windows will install it.** Windows refuses to install
  an unsigned `.msix`. To test the MSIX locally you must sign it with a certificate whose
  subject matches the manifest `Publisher` (`CN=Omnimizo`) and trust that certificate on
  the machine (or re-pack with your own publisher identity and publish via the Microsoft
  Store or a trusted code-signing certificate).

## Signing manually with `signtool.exe`

Locate `signtool.exe` from the Windows 10/11 SDK (usually under
`C:\Program Files (x86)\Windows Kits\10\bin\<sdk-version>\x64\signtool.exe`).

```powershell
signtool.exe sign `
  /fd SHA256 `
  /f path\to\certificate.pfx `
  /p "<password>" `
  /tr http://timestamp.digicert.com `
  /td SHA256 `
  omnimizo.exe
```

Run the same command against `omnimizo-<version>-windows-x64.msi` and
`omnimizo-<version>-windows-x64.msix` (sign `omnimizo.exe` *before* building the MSI and
MSIX so the packaged executable is signed too).

Verify signatures:

```powershell
signtool.exe verify /pa /v omnimizo.exe
signtool.exe verify /pa /v omnimizo-<version>-windows-x64.msi
signtool.exe verify /pa /v omnimizo-<version>-windows-x64.msix
```

## Local self-signed certificate for MSIX sideloading

For local testing only (do **not** distribute self-signed certificates to end users):

```powershell
$cert = New-SelfSignedCertificate `
  -Type Custom `
  -Subject "CN=Omnimizo" `
  -KeyUsage DigitalSignature `
  -FriendlyName "Omnimizo Local Test" `
  -CertStoreLocation "Cert:\CurrentUser\My" `
  -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")

$password = ConvertTo-SecureString -String "change-me" -Force -AsPlainText
Export-PfxCertificate -Cert $cert -FilePath .\omnimizo-test.pfx -Password $password
Export-Certificate -Cert $cert -FilePath .\omnimizo-test.cer
```

Import `omnimizo-test.cer` into **Local Computer → Trusted People** (or **Trusted Root
Certification Authorities**) only on the test machine, then sign the `.msix` with
`omnimizo-test.pfx`.

Note: if you sign with a CA-issued code-signing certificate whose subject is not
`CN=Omnimizo`, update `<Identity Publisher="...">` in `packaging/msix/AppxManifest.xml` to
match the certificate's exact `Subject` string before packing.

## Automated signing in GitHub Releases

`.github/workflows/release.yml` automatically signs `omnimizo.exe`, the `.msi`, and the
`.msix` when both repository secrets are configured:

| Secret | Description |
| --- | --- |
| `WINDOWS_CERT_PFX_BASE64` | Base64-encoded contents of your code-signing `.pfx` file |
| `WINDOWS_CERT_PASSWORD` | Password protecting the `.pfx` file |
| `WINDOWS_TIMESTAMP_URL` | Optional RFC 3161 timestamp URL (defaults to `http://timestamp.digicert.com`) |

If those secrets are unset, the release workflow still succeeds and publishes clearly
unsigned artifacts plus `SHA256SUMS.txt`. Never commit certificates, `.pfx` files, or
passwords to git.
