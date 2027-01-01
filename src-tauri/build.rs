use std::{
    env,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

const SEVEN_ZIP_VERSION: &str = "26.07";
const SEVEN_ZIP_SIGNATURE: &[u8] = b"7z\xBC\xAF'\x1C";

enum PackageFormat {
    WindowsInstaller,
    TarXz,
    Zip,
}

struct CodecPackage {
    version: &'static str,
    file_name: &'static str,
    url: &'static str,
    sha256: &'static str,
}

struct SevenZipPackage {
    platform: &'static str,
    // Windows 使用官方 7-Zip 和单独的 Zstd 插件；Linux x64/arm64 使用 7-Zip-zstd。
    // Linux x86 与 macOS 暂时维持官方 7-Zip。
    version: &'static str,
    file_name: &'static str,
    url: &'static str,
    sha256: &'static str,
    executable: &'static str,
    required_library: Option<&'static str>,
    format: PackageFormat,
    license_file_name: &'static str,
    /// 压缩包内不含许可证时，从该地址下载（url, sha256）。
    license_download: Option<(&'static str, &'static str)>,
    codec: Option<&'static CodecPackage>,
}

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is required"));
    let _ = dotenvy::from_path(manifest_dir.join("../.env"));
    forward_env("BGM_APP_SECRET");
    prepare_seven_zip(&manifest_dir).unwrap_or_else(|error| panic!("准备内置 7-Zip 失败: {error}"));
    #[cfg(target_os = "windows")]
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
    tauri_build::build()
}

fn prepare_seven_zip(manifest_dir: &Path) -> Result<(), String> {
    let package = current_seven_zip_package()?;
    // 该目录由 CI 单独缓存；缓存未命中时从对应上游发布地址下载并校验 7-Zip。
    let resource_root = manifest_dir.join("target/7zip");
    let executable = resource_root.join(package.executable);

    println!("cargo:rerun-if-changed=build.rs");
    println!(
        "cargo:rerun-if-changed={}",
        resource_root.join(".build-info").display()
    );
    if package.codec.is_some() {
        println!(
            "cargo:rerun-if-changed={}",
            resource_root.join("Codecs/zstd.dll").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            resource_root.join("Codecs/LICENSE").display()
        );
    }
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_OS");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ARCH");

    if seven_zip_is_cached(&resource_root, package, &executable) {
        ensure_executable_permission(&executable)?;
        return Ok(());
    }

    let target_dir = resource_root
        .parent()
        .ok_or_else(|| "无法定位 Cargo target 目录".to_string())?;
    let staging = target_dir.join(format!(".7zip-staging-{}", std::process::id()));
    remove_directory_if_exists(&staging)?;
    fs::create_dir_all(&staging).map_err(|error| format!("创建 7-Zip 暂存目录失败: {error}"))?;

    let result = prepare_seven_zip_files(package, &resource_root, &staging);
    let cleanup_result = remove_directory_if_exists(&staging);
    result?;
    cleanup_result
}

fn prepare_seven_zip_files(
    package: &SevenZipPackage,
    resource_root: &Path,
    staging: &Path,
) -> Result<(), String> {
    let archive_path = staging.join(package.file_name);
    download_file(package.url, &archive_path)?;
    verify_sha256(&archive_path, package.sha256)?;

    let extracted = staging.join("extracted");
    match package.format {
        PackageFormat::WindowsInstaller => extract_windows_installer(&archive_path, &extracted)?,
        PackageFormat::TarXz => extract_tar_xz(&archive_path, &extracted)?,
        PackageFormat::Zip => extract_zip(&archive_path, &extracted)?,
    }
    let codec_extracted = if let Some(codec) = package.codec {
        let codec_archive = staging.join(codec.file_name);
        download_file(codec.url, &codec_archive)?;
        verify_sha256(&codec_archive, codec.sha256)?;
        let extracted = staging.join("codec-extracted");
        extract_7z(&codec_archive, &extracted)?;
        Some(extracted)
    } else {
        None
    };

    remove_directory_if_exists(resource_root)?;
    fs::create_dir_all(resource_root)
        .map_err(|error| format!("创建 7-Zip 输出目录失败: {error}"))?;

    copy_extracted_file(&extracted, package.executable, resource_root)?;
    if let Some(library) = package.required_library {
        copy_extracted_file(&extracted, library, resource_root)?;
    }
    if let Some(codec_extracted) = codec_extracted {
        let codec_root = resource_root.join("Codecs");
        fs::create_dir_all(&codec_root)
            .map_err(|error| format!("创建 7-Zip 插件目录失败: {error}"))?;
        copy_extracted_file(&codec_extracted, "zstd.dll", &codec_root)?;
        copy_extracted_file(&codec_extracted, "LICENSE", &codec_root)?;
    }
    match package.license_download {
        Some((url, sha256)) => {
            let license_path = resource_root.join(package.license_file_name);
            download_file(url, &license_path)?;
            verify_sha256(&license_path, sha256)?;
        }
        None => copy_license(&extracted, resource_root, package.license_file_name)?,
    }
    fs::write(
        resource_root.join("NOTICE.md"),
        match package.codec {
            Some(codec) => format!(
                "7-Zip {} and Zstd codec {} are bundled at build time.\n7-Zip source: {}\n7-Zip license: {}\nCodec source: {}\nCodec license: Codecs/LICENSE\n",
                package.version, codec.version, package.url, package.license_file_name, codec.url
            ),
            None => format!(
                "7-Zip {} is bundled at build time.\nSource: {}\nLicense and redistribution terms: see {}.\n",
                package.version, package.url, package.license_file_name
            ),
        },
    )
    .map_err(|error| format!("写入 7-Zip NOTICE 失败: {error}"))?;
    fs::write(
        resource_root.join(".build-info"),
        seven_zip_build_info(package),
    )
    .map_err(|error| format!("写入 7-Zip 构建标记失败: {error}"))?;
    ensure_executable_permission(&resource_root.join(package.executable))
}

fn current_seven_zip_package() -> Result<&'static SevenZipPackage, String> {
    static WINDOWS_X64_CODEC: CodecPackage = CodecPackage {
        version: "26.05-zstd-v1.5.7-R1",
        file_name: "Codecs-x64.7z",
        url: "https://github.com/7-Zip-ZS/7-Zip-zstd/releases/download/v26.05-v1.5.7-R1/Codecs-x64.7z",
        sha256: "58617cda5a1797628d0dad48928859a8626055b1066ac9a6ca78c951882d7172",
    };
    static WINDOWS_X86_CODEC: CodecPackage = CodecPackage {
        version: "26.05-zstd-v1.5.7-R1",
        file_name: "Codecs-x86.7z",
        url: "https://github.com/7-Zip-ZS/7-Zip-zstd/releases/download/v26.05-v1.5.7-R1/Codecs-x86.7z",
        sha256: "d46058ded53910a7dba3a5180d88a1dbe7a629034c463a63f272cdca2d45fea4",
    };
    static WINDOWS_ARM64_CODEC: CodecPackage = CodecPackage {
        version: "26.05-zstd-v1.5.7-R1",
        file_name: "Codecs-arm64.7z",
        url: "https://github.com/7-Zip-ZS/7-Zip-zstd/releases/download/v26.05-v1.5.7-R1/Codecs-arm64.7z",
        sha256: "def6e68e480dec38c14cb91d996212d8ca7f887952af402495cdaaf30b26a990",
    };
    static WINDOWS_X64: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "windows-x64",
        file_name: "7z2607-x64.exe",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607-x64.exe",
        sha256: "8e060d5a418d7f546bfe731676c8eccf7955f529f17b15a33bf4059200c37e49",
        executable: "7z.exe",
        required_library: Some("7z.dll"),
        format: PackageFormat::WindowsInstaller,
        license_file_name: "License.txt",
        license_download: None,
        codec: Some(&WINDOWS_X64_CODEC),
    };
    static WINDOWS_X86: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "windows-x86",
        file_name: "7z2607.exe",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607.exe",
        sha256: "7c6d5ef34280b52054b140a7879556bb355e409ca78614f5f93069b2bfe73506",
        executable: "7z.exe",
        required_library: Some("7z.dll"),
        format: PackageFormat::WindowsInstaller,
        license_file_name: "License.txt",
        license_download: None,
        codec: Some(&WINDOWS_X86_CODEC),
    };
    static WINDOWS_ARM64: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "windows-arm64",
        file_name: "7z2607-arm64.exe",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607-arm64.exe",
        sha256: "bec93af5b000d67803afe3190fff6d4194132fadd77aaf1719eeedbd86b54178",
        executable: "7z.exe",
        required_library: Some("7z.dll"),
        format: PackageFormat::WindowsInstaller,
        license_file_name: "License.txt",
        license_download: None,
        codec: Some(&WINDOWS_ARM64_CODEC),
    };
    // 26.05 的 Linux x64 包要求 x86-64-v3，保留旧版以兼容老 CPU（上游 #597）。
    static LINUX_X64: SevenZipPackage = SevenZipPackage {
        version: "26.02-zstd-v1.5.7-R2",
        platform: "linux-x64",
        file_name: "linux-gcc-x64.zip",
        url: "https://github.com/mcmilk/7-Zip-zstd/releases/download/v26.02-v1.5.7-R2/linux-gcc-x64.zip",
        sha256: "be246e5a284d3b5e738bad5cbb24c2662996ddb9776e09575b5099ab53fa0ba3",
        executable: "7zz",
        required_library: None,
        format: PackageFormat::Zip,
        license_file_name: "COPYING",
        license_download: Some((
            "https://raw.githubusercontent.com/mcmilk/7-Zip-zstd/v26.02-v1.5.7-R2/COPYING",
            "efd01ecf087d0345468c57f7146879952c39c8daf4c461876a95de1c0d1722f3",
        )),
        codec: None,
    };
    static LINUX_X86: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "linux-x86",
        file_name: "7z2607-linux-x86.tar.xz",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607-linux-x86.tar.xz",
        sha256: "7da8cc9918df03d19a4319e818d5cd80df14ad870af6e9a83c7bf5906fdf1d92",
        executable: "7zz",
        required_library: None,
        format: PackageFormat::TarXz,
        license_file_name: "License.txt",
        license_download: None,
        codec: None,
    };
    // 26.05 的 GCC 版依赖 glibc 2.38，Clang 版仍可用于 Ubuntu 22.04。
    static LINUX_ARM64: SevenZipPackage = SevenZipPackage {
        version: "26.05-zstd-v1.5.7-R1",
        platform: "linux-arm64",
        file_name: "linux-clang-arm64.zip",
        url: "https://github.com/7-Zip-ZS/7-Zip-zstd/releases/download/v26.05-v1.5.7-R1/linux-clang-arm64.zip",
        sha256: "7e4de088bac09186bd98b6ab1a95c164b778112b7837da0543b647936a9f0823",
        executable: "7zz",
        required_library: None,
        format: PackageFormat::Zip,
        license_file_name: "COPYING",
        license_download: Some((
            "https://raw.githubusercontent.com/7-Zip-ZS/7-Zip-zstd/v26.05-v1.5.7-R1/COPYING",
            "efd01ecf087d0345468c57f7146879952c39c8daf4c461876a95de1c0d1722f3",
        )),
        codec: None,
    };
    static MACOS_X64: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "macos-x64",
        file_name: "7z2607-mac-x64.tar.xz",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607-mac-x64.tar.xz",
        sha256: "83490a0d33191e104116c885673b9f1174e78884e70d981dbdc513e027dac359",
        executable: "7zz",
        required_library: None,
        format: PackageFormat::TarXz,
        license_file_name: "License.txt",
        license_download: None,
        codec: None,
    };
    static MACOS_ARM64: SevenZipPackage = SevenZipPackage {
        version: SEVEN_ZIP_VERSION,
        platform: "macos-arm64",
        file_name: "7z2607-mac.tar.xz",
        url: "https://github.com/ip7z/7zip/releases/download/26.07/7z2607-mac.tar.xz",
        sha256: "c3278c141c50d4dbd3a6e884a88ef25802f1b64bdbdd49ee1525c180c58cf400",
        executable: "7zz",
        required_library: None,
        format: PackageFormat::TarXz,
        license_file_name: "License.txt",
        license_download: None,
        codec: None,
    };

    let target_os = env::var("CARGO_CFG_TARGET_OS")
        .map_err(|error| format!("读取目标操作系统失败: {error}"))?;
    let target_arch =
        env::var("CARGO_CFG_TARGET_ARCH").map_err(|error| format!("读取目标架构失败: {error}"))?;

    match (target_os.as_str(), target_arch.as_str()) {
        ("windows", "x86_64") => Ok(&WINDOWS_X64),
        ("windows", "x86") => Ok(&WINDOWS_X86),
        ("windows", "aarch64") => Ok(&WINDOWS_ARM64),
        ("linux", "x86_64") => Ok(&LINUX_X64),
        ("linux", "x86") => Ok(&LINUX_X86),
        ("linux", "aarch64") => Ok(&LINUX_ARM64),
        ("macos", "x86_64") => Ok(&MACOS_X64),
        ("macos", "aarch64") => Ok(&MACOS_ARM64),
        _ => Err(format!(
            "7-Zip {SEVEN_ZIP_VERSION} 不支持目标平台 {target_os}/{target_arch}"
        )),
    }
}

fn seven_zip_is_cached(resource_root: &Path, package: &SevenZipPackage, executable: &Path) -> bool {
    let build_info = seven_zip_build_info(package);
    let library_exists = package
        .required_library
        .is_none_or(|library| resource_root.join(library).is_file());

    fs::read_to_string(resource_root.join(".build-info")).is_ok_and(|value| value == build_info)
        && executable.is_file()
        && library_exists
        && resource_root.join(package.license_file_name).is_file()
        && package.codec.is_none_or(|_| {
            resource_root.join("Codecs/zstd.dll").is_file()
                && resource_root.join("Codecs/LICENSE").is_file()
        })
}

fn seven_zip_build_info(package: &SevenZipPackage) -> String {
    let mut value = format!("{}\n{}\n", package.version, package.platform);
    if let Some(codec) = package.codec {
        value.push_str(&format!("{}\n{}\n", codec.version, codec.sha256));
    }
    value
}

fn download_file(url: &str, destination: &Path) -> Result<(), String> {
    println!("cargo:warning=正在下载内置 7-Zip: {url}");
    let mut response = ureq::get(url)
        .call()
        .map_err(|error| format!("下载 7-Zip 失败: {error}"))?;
    if !response.status().is_success() {
        return Err(format!("下载 7-Zip 返回异常状态: {}", response.status()));
    }

    let temporary = destination.with_extension("part");
    let mut output =
        File::create(&temporary).map_err(|error| format!("创建 7-Zip 下载文件失败: {error}"))?;
    let mut reader = response.body_mut().as_reader();
    io::copy(&mut reader, &mut output)
        .map_err(|error| format!("写入 7-Zip 下载文件失败: {error}"))?;
    output
        .flush()
        .map_err(|error| format!("刷新 7-Zip 下载文件失败: {error}"))?;
    fs::rename(&temporary, destination)
        .map_err(|error| format!("完成 7-Zip 下载文件失败: {error}"))?;
    Ok(())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|error| format!("读取 7-Zip 下载文件失败: {error}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 32 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("校验 7-Zip 下载文件失败: {error}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    let actual = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "7-Zip SHA-256 校验失败，期望 {expected}，实际 {actual}"
        ))
    }
}

fn extract_windows_installer(package: &Path, destination: &Path) -> Result<(), String> {
    if extract_7z(package, destination).is_ok() {
        return Ok(());
    }

    let bytes =
        fs::read(package).map_err(|error| format!("读取 7-Zip Windows 安装包失败: {error}"))?;
    for (offset, window) in bytes.windows(SEVEN_ZIP_SIGNATURE.len()).enumerate() {
        if window != SEVEN_ZIP_SIGNATURE {
            continue;
        }

        remove_directory_if_exists(destination)?;
        let embedded_archive = destination.with_extension("7z");
        fs::write(&embedded_archive, &bytes[offset..])
            .map_err(|error| format!("写入 7-Zip Windows 内嵌归档失败: {error}"))?;
        let extracted = extract_7z(&embedded_archive, destination).is_ok();
        let _ = fs::remove_file(&embedded_archive);
        if extracted {
            return Ok(());
        }
    }

    Err("无法从 Windows 7-Zip 安装包中提取归档内容".to_string())
}

fn extract_7z(archive: &Path, destination: &Path) -> Result<(), String> {
    remove_directory_if_exists(destination)?;
    fs::create_dir_all(destination).map_err(|error| format!("创建 7-Zip 解压目录失败: {error}"))?;
    sevenz_rust2::decompress_file(archive, destination)
        .map_err(|error| format!("解压 7-Zip 安装包失败: {error}"))
}

fn extract_tar_xz(archive: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| format!("创建 7-Zip 解压目录失败: {error}"))?;
    let file = File::open(archive).map_err(|error| format!("读取 7-Zip 压缩包失败: {error}"))?;
    let decoder = xz2::read::XzDecoder::new(BufReader::new(file));
    tar::Archive::new(decoder)
        .unpack(destination)
        .map_err(|error| format!("解压 7-Zip 压缩包失败: {error}"))
}

fn extract_zip(archive: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| format!("创建 7-Zip 解压目录失败: {error}"))?;
    let file = File::open(archive).map_err(|error| format!("读取 7-Zip 压缩包失败: {error}"))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|error| format!("解析 7-Zip 压缩包失败: {error}"))?;
    zip.extract(destination)
        .map_err(|error| format!("解压 7-Zip 压缩包失败: {error}"))
}

fn copy_extracted_file(
    extracted: &Path,
    file_name: &str,
    destination_dir: &Path,
) -> Result<(), String> {
    let source = find_file(extracted, file_name)?;
    fs::copy(&source, destination_dir.join(file_name))
        .map_err(|error| format!("复制内置 7-Zip 文件 {file_name} 失败: {error}"))?;
    Ok(())
}

fn copy_license(
    extracted: &Path,
    resource_root: &Path,
    license_file_name: &str,
) -> Result<(), String> {
    let source =
        find_file(extracted, "License.txt").or_else(|_| find_file(extracted, "license.txt"))?;
    fs::copy(source, resource_root.join(license_file_name))
        .map_err(|error| format!("复制 7-Zip 许可证 {license_file_name} 失败: {error}"))?;
    Ok(())
}

fn find_file(directory: &Path, file_name: &str) -> Result<PathBuf, String> {
    let entries =
        fs::read_dir(directory).map_err(|error| format!("读取 7-Zip 解压目录失败: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("读取 7-Zip 解压目录条目失败: {error}"))?;
        let path = entry.path();
        if path.is_file() && entry.file_name() == file_name {
            return Ok(path);
        }
        if path.is_dir()
            && let Ok(path) = find_file(&path, file_name)
        {
            return Ok(path);
        }
    }

    Err(format!("7-Zip 解压内容中缺少 {file_name}"))
}

fn remove_directory_if_exists(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_dir_all(path)
            .map_err(|error| format!("清理目录 {} 失败: {error}", path.display()))?;
    }
    Ok(())
}

#[cfg(unix)]
fn ensure_executable_permission(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let metadata = fs::metadata(path).map_err(|error| format!("读取 7-Zip 权限失败: {error}"))?;
    let mut permissions = metadata.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions)
        .map_err(|error| format!("设置 7-Zip 执行权限失败: {error}"))
}

#[cfg(not(unix))]
fn ensure_executable_permission(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn forward_env(name: &str) {
    println!("cargo:rerun-if-env-changed={}", name);
    println!("cargo:rerun-if-changed=../.env");

    if let Ok(value) = env::var(name) {
        let value = value.trim();
        if !value.is_empty() {
            println!("cargo:rustc-env={name}={value}");
        }
    }
}
