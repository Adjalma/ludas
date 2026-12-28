## LUDAS 1.0.0 for VS Code · Windows x64 and Linux x64

**Portable** runs a teaching subset locally without Rust. Open a trusted folder, choose **LUDAS Portable: New example** and use `.ludasp` files with synthetic data.

**Native** includes the compiler and SDK for `.ludas`. Choose the VSIX for your OS. Native builds require Rust 1.100.1 and linking tools. Windows requires MSVC and Windows SDK. Linux requires glibc and C development tools. Web and PostgreSQL may also need CMake and NASM.

In VS Code, select **Extensions → … → Install from VSIX…**. Installing Native replaces the earlier LUDAS preview in that profile.

## Português

**Portable** executa um subconjunto educacional sem Rust. Abra uma pasta confiável, escolha **LUDAS Portable: Novo exemplo** e use arquivos `.ludasp` com dados fictícios.

**Native** inclui o compilador e o SDK para `.ludas`. Escolha o VSIX do seu sistema. A compilação usa Rust 1.100.1 e ferramentas de vinculação. No Windows, requer MSVC e Windows SDK. No Linux, glibc e ferramentas de desenvolvimento C. Web e PostgreSQL podem exigir CMake e NASM.

No VS Code, escolha **Extensões → … → Instalar do VSIX…**. Native substitui a prévia anterior no perfil.

### Verification · Verificação

Check the public key fingerprint independently. Confira a impressão digital da chave por canal independente. SHA-256 SPKI DER `041fb868f85268a013583b9b6868432ed8f1442f1f48e732a40119026da4e075`.

```sh
openssl pkey -pubin -in ludas.pub -outform DER | openssl dgst -sha256
openssl pkeyutl -verify -rawin -pubin -inkey ludas.pub -in LUDAS-Portable-1.0.0.vsix -sigfile LUDAS-Portable-1.0.0.vsix.sig
```

Use the corresponding filename for Native. Para Native, substitua os dois nomes pelos da sua plataforma.

GitHub's automatic source archives refer to the earlier public compiler preview. The three VSIX assets are the extension release. Os arquivos de fonte automáticos do GitHub correspondem à prévia pública anterior do compilador. Os três VSIX são a distribuição das extensões.
