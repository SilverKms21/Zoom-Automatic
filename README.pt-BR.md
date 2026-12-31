[English](README.md) | **Português (Brasil)**

# Zoom Automatic

Utilitário desktop nativo para Linux feito em **Rust** e **Slint**, com interface escura inspirada no macOS, que automatiza cortes dinâmicos de câmera (*punch-in* e *smooth zoom*) baseados nas pausas da fala e mantém o apresentador enquadrado por meio de detecção facial.

Reescrito em Rust na **v2.0.0**, o **Zoom Automatic** envia quadros crus diretamente entre o `ffmpeg` e o Rust em passagem única — evitando arquivos de vídeo temporários em disco — preserva a trilha de áudio original sem recompressão e exporta um `.mp4` pronto para qualquer editor de vídeo (incluindo editores via Flatpak ou AppImage).

---

## Funcionalidades

* **Pipeline Nativo em Passagem Única:** Lê quadros `rgb24` direto do FFmpeg, processa em Rust com redimensionamento bicúbico Catmull-Rom em paralelo (`rayon`) e grava direto no encoder H.264, sem gerar `.mp4` intermediário.
* **Detecção Automática de Pausas:** Analisa o áudio via FFmpeg (`silencedetect`, `-32dB`, silêncio mínimo de `0.25s`) para posicionar os cortes de zoom nos intervalos naturais entre frases.
* **Face Lock (Enquadramento Facial):** Usa detecção facial nativa em Rust via `rustface` (modelo opcional `seeta_fd_frontal_v1.0.bin`). Sem o modelo, aplica automaticamente um ponto de ancoragem superior-central `(0.5, 0.40)`.
* **Aba de Pré-visualização Rápida (30s):** Cria um cache proxy JPEG em memória RAM com os primeiros 30 segundos (até `560×315`, limitado a `24 fps`, normalmente ~18–25 MB de RAM) para reprodução fluida sincronizada por relógio real, linha do tempo interativa, salto entre cortes e **Guia de Corte** opcional (área externa escurecida, moldura azul e mira verde no ponto de ancoragem).
* **Dois Estilos de Movimento:**
  * **Corte Seco (`punch`):** Transição instantânea entre o plano aberto (`1.0x`) e o plano aproximado.
  * **Suave (`smooth`):** Aproximação e recuo progressivos com curva *ease-in-out* (rampa de `0.35s`).
* **Controles Ajustáveis:** Steppers para **Zoom** (`1.10x`–`1.60x`, passo de `0.02x`, padrão `1.22x`) e **Intervalo** (`1.5s`–`10.0s`, passo de `0.5s`, padrão `3.5s`), além de caixas de diálogo nativas do sistema (`rfd`) com proteção contra sobrescrita do arquivo original.
* **Exportação Flexível:** Chave para escolher entre exportar o **vídeo completo** ou apenas o **trecho de 30 segundos** em H.264 (`libx264`, `-preset fast`, `-crf 18`, `yuv420p`, dimensões ajustadas para números pares) com cópia direta do áudio original (`-c:a copy`).

---

## Dependências

### 1. Executável Compilado para Linux (`zoom-automatic`)
O binário nativo não exige Python nem frameworks externos de interface. Apenas o **FFmpeg** (que inclui o `ffprobe`) precisa estar instalado no sistema:

* **Ubuntu / Debian / Linux Mint:**
  ```bash
  sudo apt update && sudo apt install -y ffmpeg
  ```
* **Fedora:**
  ```bash
  sudo dnf install -y ffmpeg
  ```
* **Arch Linux:**
  ```bash
  sudo pacman -S ffmpeg
  ```

### 2. Compilar pelo Código-Fonte
Além do **FFmpeg** (`ffprobe`), a compilação local exige:

* **Toolchain Rust** (`rustc` e `cargo`, instalado via [rustup](https://rustup.rs/)).
* **Bibliotecas de compilação e janela do Linux** (os nomes variam conforme a distribuição; exemplo para Ubuntu / Debian / Mint):
  ```bash
  sudo apt update && sudo apt install -y \
    build-essential pkg-config ffmpeg \
    libfontconfig1-dev libxkbcommon-dev libwayland-dev libx11-dev
  ```
* **Crates Rust** (gerenciadas automaticamente pelo `Cargo.toml`):
  * `slint` / `slint-build` (`1.9`) — interface declarativa compilada para código nativo (sem WebView/Chromium).
  * `rfd` (`0.15`) — seletores nativos de abrir e salvar arquivos.
  * `rayon` (`1.10`) — redimensionamento bicúbico multi-thread na exportação.
  * `image` (`0.25`, feature `jpeg`) — codificação e decodificação do cache proxy JPEG na RAM.
  * `regex` (`1.11`) — leitura dos timestamps do `silencedetect` do FFmpeg.
  * `rustface` (`0.1.7`) — detecção facial frontal nativa.

### 3. Modelo Opcional do Face Lock (`rustface`)
Para ativar a detecção facial real em vez da ancoragem padrão `(0.5, 0.40)`, coloque o arquivo `seeta_fd_frontal_v1.0.bin` em um destes caminhos:
* `models/seeta_fd_frontal_v1.0.bin` (na pasta do projeto ou ao lado do executável)
* `seeta_fd_frontal_v1.0.bin` (na pasta do projeto ou ao lado do executável)

---

## Como Usar (Executável Linux)

1. Baixe o binário **`zoom-automatic`** na aba **[Releases](../../releases)**.
2. Dê permissão de execução ao arquivo:
   ```bash
   chmod +x zoom-automatic
   ```
3. Inicie pelo terminal ou gerenciador de arquivos:
   ```bash
   ./zoom-automatic
   ```
4. Escolha o **Vídeo Original** e **Onde Salvar**, ajuste **Estilo**, **Zoom** e **Intervalo**, confira os cortes na aba **Pré-visualização** e clique em **Exportar Vídeo Completo** (ou desative a opção de vídeo completo para exportar apenas os 30s).

---

## Como Compilar pelo Código-Fonte

1. Clone o repositório e entre na pasta do projeto:
   ```bash
   git clone [https://github.com/oudim/zoom-automatic.git](https://github.com/oudim/zoom-automatic.git)
   cd zoom-automatic
   ```

2. Compile o executável otimizado (`opt-level = 3`, LTO `thin`, binário com `strip`):
   ```bash
   cargo build --release
   ```

3. Execute o programa:
   ```bash
   ./target/release/zoom-automatic
   ```

---

## Estrutura do Projeto

```text
zoom-automatic/
├── Cargo.toml               # Dependências Rust e perfil de otimização release
├── build.rs                 # Compilação da interface Slint em tempo de build
├── .gitignore               # Ignora /target/, models/*.bin e vídeos locais de teste
├── LICENSE                  # Licença MIT
├── README.md                # Documentação em inglês
├── README.pt-BR.md          # Documentação em português (Brasil)
├── models/                  # Modelo opcional SeetaFace (seeta_fd_frontal_v1.0.bin)
├── ui/
│   ├── components.slint     # Paleta macOS Dark e widgets customizados
│   └── app.slint            # Janela principal (abas Configurar e Pré-visualização)
└── src/
    ├── main.rs              # Integração Slint ↔ Rust, diálogos, timer e threads
    └── core/
        ├── mod.rs
        ├── analyzer.rs      # Metadados (ffprobe), pausas (FFmpeg) e ancoragem (rustface)
        ├── zoom_engine.rs   # Keyframes, curva ease-in-out e geometria de recorte
        ├── image_ops.rs     # Resize bilinear, Catmull-Rom paralelo e guia de corte
        ├── preview_engine.rs# Cache proxy JPEG de 30s em memória RAM
        └── renderer.rs      # Pipeline em passagem única FFmpeg -> Rust -> FFmpeg H.264
```

---

## Licença

Distribuído sob a licença **MIT**. Consulte o arquivo [LICENSE](LICENSE) para mais detalhes.
