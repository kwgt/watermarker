# Watermarker

JPEG画像をリサイズし、透過PNGのロゴを重ねて保存するCLIツールです。複数ファイルやディレクトリをまとめて処理でき、ExifのOrientationに応じて画像の向きも補正します。

## ビルド方法

以下の環境を用意してください。

- Rust / Cargo（Rust 2024 editionに対応するツールチェーン）
- C/C++のビルド環境（依存するMozJPEGのコンパイル用。WindowsではVisual Studio Build Toolsの「C++によるデスクトップ開発」など）
- NASM（MozJPEGのSIMD機能を有効にしているため）

プロジェクトのルートで実行します。

```sh
cargo build --release --locked
```

実行ファイルはWindowsでは `target/release/watermarker.exe`、その他の環境では `target/release/watermarker` に生成されます。以降の例は実行ファイルをPATHの通った場所に配置したものとします。Windowsでビルド直後に実行する場合は、`watermarker` を `.\target\release\watermarker.exe` に置き換えてください。

Cargoから直接実行することもできます。

```sh
cargo run --release --locked -- --help
```

## 使用方法

```text
watermarker [OPTIONS] <INPUTS>...
```

ロゴ画像と入力JPEGを用意し、出力先ディレクトリを事前に作成してください。

```sh
mkdir output
watermarker -l ./logo.png -o ./output ./photo.jpg
```

複数のファイルやディレクトリも指定できます。ディレクトリ内は再帰的に探索し、拡張子が `.jpg` または `.jpeg` のファイルを処理します（大文字・小文字は区別しません）。

```sh
watermarker -l ./logo.png -p BOTTOM_RIGHT -r FullHD -o ./output ./photos ./photo.jpg
```

### CLIオプション

| オプション | 内容 |
| --- | --- |
| `-c, --config-file <FILE>` | 読み込むTOML設定ファイル。省略時はOS標準の設定ディレクトリを参照します。 |
| `-o, --output-path <PATH>` | 出力先ディレクトリ。省略時は設定ファイルの値、どちらにも指定がなければカレントディレクトリです。 |
| `-l, --logo-file-path <PATH>` | 重ねるロゴ画像のパス。透過PNGを使用します。CLIまたは設定ファイルで指定が必要です。 |
| `-p, --logo-position <POSITION>` | ロゴ位置。`TOP_LEFT` / `TOP_RIGHT` / `BOTTOM_LEFT` / `BOTTOM_RIGHT` / `CENTER`。既定値は右下です。 |
| `-r, --resolution <RESOLUTION>` | 出力の画素数の目安。プリセット名または `1280x720` のような形式で指定します。既定値は `HD` です。 |
| `-f, --force` | 既存の出力ファイルの上書きを許可します。省略時は既存ファイルをスキップします。 |
| `-s, --show-options` | 適用される設定を表示して終了します。入力パス、ロゴ画像、出力先の検証とロゴの読み込みは実行されます。 |
| `-h, --help` | ヘルプを表示します。 |
| `-V, --version` | バージョンを表示します。 |

### 解像度

プリセット名は大文字・小文字を区別しません。

| プリセット | 基準となるサイズ |
| --- | --- |
| `QVGA` | 320 × 240 |
| `VGA` | 640 × 480 |
| `SVGA` | 800 × 600 |
| `HD` | 1280 × 720 |
| `QuadVGA` | 1280 × 960 |
| `FullHD` | 1920 × 1080 |

リサイズでは元画像のアスペクト比を維持し、指定した幅×高さとほぼ同じ総画素数になるように拡大・縮小します。たとえば、縦横比が4:3の画像に `HD` を指定しても、出力サイズが1280×720になるわけではありません。ロゴはリサイズ後の画像に元のピクセルサイズで重ねます。

## 設定ファイル

設定ファイルはTOML形式です。次の例を `config.toml` として保存し、各パスを利用環境に合わせて変更してください。リポジトリ内の既存の `config.toml` にも環境固有のパスが含まれています。

```toml
[logo]
file_path = "./logo.png"
position = "BOTTOM-RIGHT"

[output]
resolution = "HD"
output_path = "./output"
```

```sh
watermarker -c ./config.toml ./photos
watermarker -c ./config.toml -r FullHD -o ./output ./photos
```

| 設定項目 | 内容 |
| --- | --- |
| `logo.file_path` | ロゴ画像のパス。 |
| `logo.position` | `TOP-LEFT` / `TOP-RIGHT` / `BOTTOM-LEFT` / `BOTTOM-RIGHT` / `CENTER`。CLIのアンダースコアとは異なり、設定ファイルではハイフンを使います。 |
| `output.resolution` | プリセット名または `"1280x720"` 形式の文字列。下記の制約があります。 |
| `output.output_path` | 作成済みの出力先ディレクトリ。 |

相対パスは実行時のカレントディレクトリを基準に解釈されます。Windowsのパスは `"C:/images/logo.png"` のように `/` を使うと記述しやすくなります。

解像度は、CLI の `--resolution`、設定ファイルの `output.resolution`、既定値の `HD` の順に採用されます。`[output]` の `resolution` は省略できます。`WxH` 形式で指定する場合は、幅と高さをそれぞれ 1 以上にしてください。

`-c` を省略した場合、以下の場所の `config.toml` を読み込みます。カレントディレクトリの `config.toml` を使う場合は `-c ./config.toml` と明示してください。

| OS | 既定の設定ファイル |
| --- | --- |
| Windows | `%LOCALAPPDATA%\watermarker\config.toml` |
| Linux | `$XDG_CONFIG_HOME/watermarker/config.toml`。未設定時は `~/.config/watermarker/config.toml`。 |
| macOS | `~/Library/Application Support/watermarker/config.toml` |

既定の設定ファイルが存在しない場合はCLIの指定だけで動作します。`-c` で指定したファイルが存在しない場合はエラーになります。

設定を確認するには、実在する入力パスとロゴを指定して実行します。

```sh
watermarker -c ./config.toml --show-options ./photos
```

## 出力時の動作と制約

- 出力先は自動作成されません。入力と同じファイル名で、指定した出力先の直下に保存されます。異なる入力が同じ出力先に衝突する場合は、書き込み前にパスを表示して終了します。`--force` を指定すると後に処理した画像で出力を上書きできます。入力画像自体を指す出力先は、`--force` 指定時もエラーになります。
- JPEG は品質 90 のベースライン JPEG として再エンコードされます。品質を変更するオプションはありません。元画像の Exif などのメタデータは出力に引き継がれません。
- Exif がない JPEG は回転・反転せずに処理します。Exif の読み取りなどで処理中にエラーが発生すると、その時点で終了します。

## ライセンス

[MIT License](LICENSE)
