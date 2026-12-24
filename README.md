# LUDAS · 1.0.0-preview.1

Experimental compiler for data processing and APIs. Linux x86-64 only in this preview.
Use trusted projects and synthetic data. This source preview has no official release signature.

Compilador experimental para dados e APIs. Prévia de fontes para Linux x86-64, sem assinatura oficial. Use projetos confiáveis e dados sintéticos. A homologação da versão estável continua em andamento.

## Build / Compilação

Install Rust 1.100.1 with Cargo, a C compiler and linker. Keep the source folder after building.
The first build needs network access to download dependencies.

Instale Rust 1.100.1 com Cargo, compilador C e vinculador. Mantenha a pasta de fontes após compilar. A primeira compilação baixa dependências. Execute na pasta extraída.

```bash
sha256sum -c SHA256SUMS
cargo build --release --locked --bin ludas
./target/release/ludas --version
./target/release/ludas new exemplo
(cd exemplo && ../target/release/ludas test)
realpath ./target/release/ludas
```

## VS Code

Set the user setting `ludas.compilerPath` to the absolute path printed above. Open the example folder and run **LUDAS: Test project**. The extension and compiler are separate.

Nas configurações de usuário, defina `ludas.compilerPath` com o caminho absoluto exibido. Abra a pasta exemplo e execute **LUDAS: Testar projeto**. Instale a extensão separadamente.

## Scope / Escopo

Original code listed in INVENTARIO.tsv is available under MIT OR Apache-2.0. See MIT.txt, Apache-2.0.txt, NOTICE.txt and AVISOS-TERCEIROS.txt. No trademark rights are granted.
The optional frames module depends on chrono 0.4.46 via Arrow and Parquet. See RUSTSEC-2026-0543 for the maintenance advisory.

Código próprio sob MIT OU Apache-2.0. Marca reservada. Consulte os avisos de terceiros. O módulo opcional frames usa chrono 0.4.46 sem manutenção via Arrow e Parquet. Veja RUSTSEC-2026-0543.
