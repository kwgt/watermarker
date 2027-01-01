/*
 * Watermarker
 *
 *  Copyright (C) 2025 Hiroshi KUWAGATA <kgt9221@gmail.com>
 */

//!
//! プログラムのエントリポイント
//!

mod cmd_args;
mod file_identity;

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use fast_image_resize::{
    FilterType, PixelType, Resizer, ResizeOptions, ResizeAlg
};
use fast_image_resize::images::Image;
use image::{ImageBuffer, RgbaImage};
use image::imageops::{
    flip_horizontal, flip_vertical, rotate180, rotate270, rotate90, overlay
};
use mozjpeg::{ColorSpace, Compress, Decompress};
use walkdir::{DirEntry, WalkDir};

use cmd_args::Options;
use file_identity::FileIdentity;

///
/// プログラムのエントリポイント
///
fn main() {
    /*
     * コマンドラインオプションのパース
     */
    let opts = match cmd_args::parse() {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {}", err);
            std::process::exit(1);
        },
    };

    if opts.is_show_options() {
        opts.show_options();
        std::process::exit(0);
    }

    /*
     * 実行関数の呼び出し
     */
    if let Err(err) = run(opts) {
        eprintln!("error: {}", err);
        std::process::exit(1);
    }
}

///
/// プログラムの実行関数
///
/// # 引数
/// * `opts` - オプション情報をパックしたオブジェクト
///
/// # 戻り値
/// プログラムが正常狩猟した場合は、`Ok(())`を返す。失敗した場合はエラー情報を
/// `Err()`でラップして返す。
///
fn run(opts: Arc<Options>) -> Result<()> {
    let mut inputs = Vec::new();
    for path in opts.inputs() {
        if path.is_file() {
            inputs.push(path);
        } else if path.is_dir() {
            inputs.extend(jpeg_files(&path).map(DirEntry::into_path));
        }
    }

    let input_files = inputs
        .iter()
        .map(|path| Ok((input_identity(path)?, path.as_path())))
        .collect::<Result<HashMap<_, _>>>()?;
    let outputs = plan_outputs(&opts, &inputs, &input_files)?;

    for (input, output) in inputs.iter().zip(&outputs) {
        proc_file(&opts, input, output, &input_files)?;
    }

    Ok(())
}

fn input_identity(path: &Path) -> Result<FileIdentity> {
    FileIdentity::from_path(path)
        .with_context(|| format!("cannot identify input {}", path.display()))
}

fn protect_input(
    output: &Path,
    identity: &FileIdentity,
    input_files: &HashMap<FileIdentity, &Path>,
) -> Result<()> {
    if let Some(input) = input_files.get(identity) {
        return Err(anyhow!(
            "output {} refers to input {}; refusing to overwrite it",
            output.display(),
            input.display()
        ));
    }
    Ok(())
}

fn plan_outputs(
    opts: &Options,
    inputs: &[PathBuf],
    input_files: &HashMap<FileIdentity, &Path>,
) -> Result<Vec<PathBuf>> {
    let output_dir = opts.output_path();
    let mut outputs = Vec::with_capacity(inputs.len());
    let mut first_input = HashMap::new();

    for input in inputs {
        let name = input.file_name()
            .ok_or_else(|| anyhow!("input has no file name: {}", input.display()))?;
        let output = output_dir.join(name);

        if !opts.is_force() {
            let earlier: &PathBuf = first_input.entry(output.clone()).or_insert(input);
            if earlier != input && earlier.canonicalize()? != input.canonicalize()? {
                return Err(anyhow!(
                    "output collision at {} for inputs {} and {}",
                    output.display(),
                    earlier.display(),
                    input.display()
                ));
            }
        }

        match FileIdentity::from_path(&output) {
            Ok(identity) => protect_input(&output, &identity, input_files)?,
            Err(err) if err.kind() == ErrorKind::NotFound => (),
            Err(err) => return Err(err)
                .with_context(|| format!("cannot identify output {}", output.display())),
        }

        outputs.push(output);
    }
    Ok(outputs)
}

///
/// JPEGファイルのリストアップ
///
/// # 引数
/// * `path` - 探査の起点となるフォルダへのパス
///
/// # 戻り値
/// JPEGファイルをリストアップしたイテレーター
///
/// # 注記
/// 引数で指定されたフォルダを起点に再帰的に降下探査しJPEGファイルをリストアッ
/// プするイテレータを返す。
///
fn jpeg_files<P>(path: P) -> impl Iterator<Item = DirEntry>
where 
    P: AsRef<Path>,
{
    WalkDir::new(path)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|s| s.to_str())
                .map(|ext| {
                    match ext.to_lowercase().as_str() {
                        "jpg" | "jpeg" => true,
                        _ => false
                    }
                })
                .unwrap_or(false)
        })
}

///
/// JPEGファイルに対する画像操作
///
/// # 引数
/// * `opts` - オプション情報をパックしたオブジェクト
/// * `input_path` - 処理対象のJPEGファイルへのパス
///
/// # 戻り値
/// 処理に成功した場合は`Ok(())`を返す。処理に失敗した場合はエラー情報を`Err()`
/// でラップして返す。
///
/// # 注記
/// オプション情報で強制書き込みが指定されていない場合かつ、出力ファイルが既に
/// 存在する場合は処理をスキップした上で`Ok(())`を返すので注意すること。
///
fn proc_file(
    opts: &Options,
    input_path: &Path,
    output_path: &Path,
    input_files: &HashMap<FileIdentity, &Path>,
) -> Result<()> {
    if !opts.is_force() && output_path.exists() {
        skip_existing(input_path, output_path);
        return Ok(());
    }

    /*
     * JPEGのデコード
     */
    let image = decode_jpeg(input_path)?;

    /*
     * 画像のリサイズ
     */
    let (width, height) = opts.resolution()
        .scaled_size(image.width(), image.height());

    let mut bg = resize_image(width, height, image)?;

    /*
     * ロゴの重畳
     */
    let logo = opts.logo_image();
    let right = width as i64 - logo.width() as i64;
    let bottom = height as i64 - logo.height() as i64;

    let (x, y) = match opts.logo_position() {
        cmd_args::Position::TopLeft => (0, 0),
        cmd_args::Position::TopRight => (right, 0),
        cmd_args::Position::BottomLeft => (0, bottom),
        cmd_args::Position::BottomRight => (right, bottom),
        cmd_args::Position::Center => (right / 2, bottom / 2),
    };

    overlay(&mut bg, logo, x, y);

    /*
     * ファイルの書き込み
     */
    let file = if opts.is_force() {
        // Check the opened file before truncation in case the path now points elsewhere.
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(output_path)?;
        protect_input(output_path, &FileIdentity::from_file(&file)?, input_files)?;
        file.set_len(0)?;
        file
    } else {
        match File::create_new(output_path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                skip_existing(input_path, output_path);
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        }
    };
    encode_jpeg(file, bg)?;

    println!("{} => {}", input_path.display(), output_path.display());

    Ok(())
}

fn skip_existing(input: &Path, output: &Path) {
    eprintln!("{} => {} skip (already exist)", input.display(), output.display());
}

///
/// JPEGファイルのデコード
///
/// # 引数
/// * `path` - デコード対象のJPEGファイルへのパス
///
/// # 戻り値
/// 処理に成功した場合はデコードした画像を`RgbaImage`オブエクトとして`Ok()`で
/// ラップして返す。失敗した場合はエラー情報を`Err()`でラップして返す。
///
fn decode_jpeg<P>(path: P) -> Result<RgbaImage>
where 
    P: AsRef<Path>
{
    let reader= BufReader::new(File::open(&path)?);

    let mut decomp = Decompress::new_reader(reader)?.rgba()?;

    let width = decomp.width() as u32;
    let height = decomp.height() as u32;
    let pixels = decomp.read_scanlines::<[u8; 4]>()?.concat();

    let image: RgbaImage = ImageBuffer::from_raw(width, height, pixels)
        .ok_or_else(|| anyhow!("invalid dimensions"))?;

    Ok(match read_exif_orientation(&path)? {
        1 => image,
        2 => flip_horizontal(&image),
        3 => rotate180(&image),
        4 => flip_vertical(&image),
        5 => flip_horizontal(&rotate90(&image)),
        6 => rotate90(&image),
        7 => flip_vertical(&rotate90(&image)),
        8 => rotate270(&image),
        _ => image,
    })
}

///
/// EXIF Orientationの読み出し
///
/// # 引数
/// * `path` - 対象ファイルのパス
///
/// # 戻り値
/// Exif Orientationの値
///
/// # 参考
/// https://qiita.com/yoya/items/4e14f696e1afd5a54403
///
fn read_exif_orientation<P>(path: P) -> Result<u32>
where 
    P: AsRef<Path>
{
    let mut buf = BufReader::new(File::open(path)?);
    let exif = match exif::Reader::new().read_from_container(&mut buf) {
        Ok(exif) => exif,
        Err(exif::Error::NotFound(_)) => return Ok(1),
        Err(err) => return Err(err.into()),
    };

    Ok(exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|field| field.value.get_uint(0))
        .unwrap_or(1))
}

///
/// JPEGファイルへのエンコード(ファイルへの出力)
///
/// # 引数
/// * `file` - エンコード結果の書き込み対象ファイル
/// * `image` - エンコード対象のイメージデータ
///
/// # 戻り値
/// 処理に成功した場合は`Ok(())`を返す。失敗した場合はエラー情報を `Err()`でラ
/// ップして返す。
///
fn encode_jpeg(file: File, image: RgbaImage) -> Result<()> {
    let writer = BufWriter::new(file);

    let mut comp = Compress::new(ColorSpace::JCS_EXT_RGBA);
    comp.set_size(image.width() as usize, image.height() as usize);
    comp.set_quality(90 as f32);
    // Baseline encoding keeps highly compressible images readable by FFmpeg 7.1.
    comp.set_optimize_scans(false);
    comp.set_optimize_coding(true);

    let mut comp = comp.start_compress(writer)?;
    comp.write_scanlines(image.as_raw().as_slice())?;
    comp.finish()?;

    Ok(())
}

///
/// 画像データのリサイズ　
///
/// # 引数
/// * `width` - ターゲットサイズの幅(ピクセル数)
/// * `height` - ターゲットサイズの高さ(ピクセル数) 
/// * `image` - リサイズ元の画像データ
///
/// # 戻り値
/// リサイズに成功した場合は、リサイズされた画像データを`Ok()`でラップして返す。
/// 処理に失敗した場合はエラー情報を`Err()`でラップして返す。
///
fn resize_image(width: u32, height: u32, image: RgbaImage)
    -> Result<RgbaImage>
{
    let mut src = Image::from_vec_u8(
        image.width(),
        image.height(),
        image.into_raw(),
        PixelType::U8x4
    )?;

    let mut dst = Image::new(width, height, PixelType::U8x4);

    let mut resizer = Resizer::new();
    let resize_opts = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));

    resizer.resize(&mut src, &mut dst, &resize_opts)?;

    Ok(RgbaImage::from_raw(width, height, dst.into_vec()).unwrap())
}
