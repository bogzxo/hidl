# Library: files and data

## json

| Call | Returns | Description |
| --- | --- | --- |
| `json.parse(source: text)` | dynamic | Parse JSON text. With a type, `let save: Save = json.parse(text)`, the result is a struct, otherwise maps and lists. |
| `json.try_parse(source: text)` | dynamic | Like `json.parse`, but returns `null` if the text or a value in it is invalid: `let save: Save? = json.try_parse(text)`. |
| `json.stringify(value: dynamic)` | text | Convert a value to JSON text for `json.parse`. |
| `json.stringify_pretty(value: dynamic)` | text | Like `json.stringify`, with one value per line. |
| `json.encode(value: dynamic, options: map)` | text | Encode a value as JSON with `pretty`, `bytes` and `tagged` options. |
| `json.get_path(value: dynamic, pointer: text)` | dynamic | The value at an RFC 6901 JSON Pointer, or null. |
| `json.read_file(path: text)` | dynamic | Parse a JSON file like `json.parse`: `let save: Save = json.read_file(path)`. Requires fs. |
| `json.write_file(path: text, value: dynamic, pretty: bool?)` | unit | Write a value to a JSON file atomically. Requires fs. |

## hor

| Call | Returns | Description |
| --- | --- | --- |
| `hor.encode(value: dynamic)` | text | Write a value as one line of HIDL data. |
| `hor.encode_pretty(value: dynamic)` | text | Write a value as formatted HIDL data. |
| `hor.decode(text: text)` | dynamic | Read HIDL data text without running any code. |
| `hor.try_decode(text: text)` | dynamic | Read HIDL data text, or return null when it is invalid. |
| `hor.apply(target: dynamic, data: dynamic)` | dynamic | Copy matching fields of loaded data onto a live object or class instance. |
| `hor.save(path: text, value: dynamic)` | unit | Save a value to a .hor file atomically. Requires fs. |
| `hor.load(path: text)` | dynamic | Load a value from a .hor file. Requires fs. |
| `hor.try_load(path: text)` | dynamic | Load a value from a .hor file, or return null. Requires fs. |

## toml

| Call | Returns | Description |
| --- | --- | --- |
| `toml.parse(source: text)` | map | Parse TOML text. With a type, `let settings: Settings = toml.parse(text)`, the result is a struct, otherwise maps and lists. |
| `toml.try_parse(source: text)` | map | Like `toml.parse`, but returns `null` if the text or a value in it is invalid. |
| `toml.stringify(value: dynamic)` | text | Encode a map or object as TOML text. |

## csv

| Call | Returns | Description |
| --- | --- | --- |
| `csv.parse(source: text, options: map?)` | list | Parse CSV text to a list. With a type, `let sales: list<Sale> = csv.parse(text)`, each row becomes a struct, otherwise a map with the header names or a list. Options: `headers` (`false` if there is no header row), `delimiter`, `trim` (remove spaces around values). |
| `csv.stringify(rows: list, options: map?)` | text | Encode a list of maps or lists as CSV text. Options: `headers`, `delimiter`, `trim`. |

## regex

| Call | Returns | Description |
| --- | --- | --- |
| `regex.is_match(pattern: text, subject: text)` | bool | Whether the pattern matches anywhere. |
| `regex.find(pattern: text, subject: text)` | RegexMatch? | The first match, or `null` if there is none. |
| `regex.find_all(pattern: text, subject: text)` | list<RegexMatch> | Every match. |
| `regex.captures(pattern: text, subject: text)` | RegexCaptures? | The groups of the first match, or `null` if there is none. |
| `regex.captures_all(pattern: text, subject: text)` | list<RegexCaptures> | The groups of every match. |
| `regex.replace(pattern: text, subject: text, replacement: text)` | text | Replace the first match. `$1` and `${name}` refer to groups. |
| `regex.replace_all(pattern: text, subject: text, replacement: text)` | text | Replace every match. `$1` and `${name}` refer to groups. |
| `regex.split(pattern: text, subject: text)` | list<text> | Split the text at every match. |
| `regex.escape(subject: text)` | text | Escape text so that a pattern matches it literally. |

## crypto

| Call | Returns | Description |
| --- | --- | --- |
| `crypto.sha256(data: dynamic)` | text | SHA-256 as lower-case hex. |
| `crypto.sha512(data: dynamic)` | text | SHA-512 as lower-case hex. |
| `crypto.blake3(data: dynamic)` | text | BLAKE3 as lower-case hex. |
| `crypto.sha256_bytes(data: dynamic)` | Buffer<u8> | SHA-256 as 32 bytes. |
| `crypto.blake3_bytes(data: dynamic)` | Buffer<u8> | BLAKE3 as 32 bytes. |
| `crypto.hmac_sha256(key: dynamic, data: dynamic)` | text | HMAC-SHA-256 of the data under the key, as lower-case hex. |
| `crypto.base64_encode(data: dynamic)` | text | Encode as padded base64. |
| `crypto.base64_decode(encoded: text)` | Buffer<u8> | Decode padded base64 to bytes. |
| `crypto.base64url_encode(data: dynamic)` | text | Encode as URL-safe base64 without padding. |
| `crypto.base64url_decode(encoded: text)` | Buffer<u8> | Decode URL-safe base64 to bytes. |
| `crypto.hex_encode(data: dynamic)` | text | Encode as lower-case hex. |
| `crypto.hex_decode(encoded: text)` | Buffer<u8> | Decode hex to bytes. |
| `crypto.constant_time_eq(a: dynamic, b: dynamic)` | bool | Compare two byte strings in constant time. |
| `crypto.uuid_v4()` | text | A new random UUID. Requires entropy. |
| `crypto.random_bytes(count: int)` | Buffer<u8> | Random bytes from the operating system. Requires entropy. |
| `crypto.random_int(min: int, max: int)` | int | A random integer from `min` to `max`, both included. Requires entropy. |
| `crypto.random_float()` | float | A random number from 0 (inclusive) to 1 (exclusive). Requires entropy. |

## compress

| Call | Returns | Description |
| --- | --- | --- |
| `compress.gzip(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as gzip, level 0 to 9. |
| `compress.gunzip(data: Buffer<u8>)` | Buffer<u8> | Decompress gzip data. |
| `compress.deflate(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as a raw deflate stream. |
| `compress.inflate(data: Buffer<u8>)` | Buffer<u8> | Decompress a raw deflate stream. |
| `compress.zlib(data: dynamic, level: int?)` | Buffer<u8> | Compress bytes or text as a zlib stream. |
| `compress.unzlib(data: Buffer<u8>)` | Buffer<u8> | Decompress a zlib stream. |
| `compress.lz4(data: dynamic)` | Buffer<u8> | Compress bytes or text as a size-prefixed LZ4 block. |
| `compress.unlz4(data: Buffer<u8>)` | Buffer<u8> | Decompress a size-prefixed LZ4 block. |
| `compress.to_text(data: Buffer<u8>)` | text | Read bytes as UTF-8 text. |

## archive

| Call | Returns | Description |
| --- | --- | --- |
| `archive.create_zip(entries: map)` | Buffer<u8> | Build a zip in memory from a map of names to text or bytes. |
| `archive.read_zip(data: Buffer<u8>)` | map<text, Buffer<u8>> | Read a zip held in memory as a map of names to bytes. |
| `archive.zip_dir(src_dir: text, dst_zip: text)` | int | Zip the files of a directory and return the entry count. Requires fs. |
| `archive.unzip(src_zip: text, dst_dir: text)` | list<text> | Extract a zip file safely and return the paths written. Requires fs. |
| `archive.list_zip(src_zip: text)` | list<ArchiveEntry> | List the entries of a zip file. Requires fs. |
| `archive.read_zip_entry(src_zip: text, entry: text)` | Buffer<u8> | Read one entry of a zip file as bytes. Requires fs. |
| `archive.read_zip_text(src_zip: text, entry: text)` | text | Read one entry of a zip file as UTF-8 text. Requires fs. |
| `archive.tar_gz_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar.gz and return the entry count. Requires fs. |
| `archive.tar_dir(src_dir: text, dst_file: text)` | int | Pack a directory as tar and return the entry count. Requires fs. |
| `archive.untar_gz(src_file: text, dst_dir: text)` | list<text> | Extract a tar.gz file safely and return the paths written. Requires fs. |
| `archive.untar(src_file: text, dst_dir: text)` | list<text> | Extract a tar file safely and return the paths written. Requires fs. |
| `archive.list_tar_gz(src_file: text)` | list<ArchiveEntry> | List the entries of a tar.gz file. Requires fs. |
| `archive.list_tar(src_file: text)` | list<ArchiveEntry> | List the entries of a tar file. Requires fs. |

## path

| Call | Returns | Description |
| --- | --- | --- |
| `path.join(a: text, b: text)` | text | Join two paths. An absolute second path replaces the first. |
| `path.join_all(parts: list<text>)` | text | Join a list of paths from left to right. |
| `path.dirname(path: text)` | text | The path without its last component. |
| `path.basename(path: text)` | text | The last component of the path. |
| `path.stem(path: text)` | text | The file name without its extension. |
| `path.ext(path: text)` | text | The extension, without the dot. |
| `path.with_ext(path: text, ext: text)` | text | The path with another extension. |
| `path.normalize(path: text)` | text | Resolve `.` and `..` without accessing the file system. |
| `path.is_absolute(path: text)` | bool | Whether the path is absolute. |
| `path.relative(path: text, base: text)` | text | The relative path from `base` to `path`. |
| `path.separator()` | text | The path separator of this system. |
| `path.absolute(path: text)` | text | The path made absolute against the working directory. Requires fs. |

## fs

| Call | Returns | Description |
| --- | --- | --- |
| `fs.read_text(path: text)` | text | Read a whole UTF-8 file as text. Requires fs. |
| `fs.try_read_text(path: text)` | text? | Read a whole UTF-8 file as text, or `null` when that is not possible. Requires fs. |
| `fs.read_bytes(path: text)` | Buffer<u8> | Read a whole file as bytes. Requires fs. |
| `fs.read_lines(path: text)` | list<text> | Read a UTF-8 file as a list of lines. Requires fs. |
| `fs.write_text(path: text, content: text, atomic: bool?)` | unit | Create or replace a file with text. Pass `true` to replace it atomically. Requires fs. |
| `fs.write_bytes(path: text, data: dynamic, atomic: bool?)` | unit | Create or replace a file with bytes. Pass `true` to replace it atomically. Requires fs. |
| `fs.append_text(path: text, content: text)` | unit | Append text to a file. Creates the file if it doesn't exist. Requires fs. |
| `fs.exists(path: text)` | bool | Whether anything exists at the path. Requires fs. |
| `fs.is_file(path: text)` | bool | Whether the path is a file. Requires fs. |
| `fs.is_dir(path: text)` | bool | Whether the path is a directory. Requires fs. |
| `fs.mkdir_all(path: text)` | unit | Create a directory and any missing parents. Requires fs. |
| `fs.remove_file(path: text)` | unit | Delete a file. Requires fs. |
| `fs.remove_dir(path: text, recursive: bool?)` | unit | Delete an empty directory, or a whole tree when `recursive` is `true`. Requires fs. |
| `fs.copy(from: text, to: text)` | unit | Copy a file, replacing the destination. Requires fs. |
| `fs.rename(from: text, to: text)` | unit | Move or rename a file or directory. Requires fs. |
| `fs.list_dir(path: text)` | list<text> | The names in a directory, sorted. Requires fs. |
| `fs.walk(path: text, max_depth: int?)` | list<FileEntry> | Everything in a directory and its subdirectories. Requires fs. |
| `fs.glob(pattern: text)` | list<text> | The paths matching a pattern such as `src/**/*.hor`. Requires fs. |
| `fs.stat(path: text)` | FileInfo | Metadata of a file or directory, for example its size. Requires fs. |
| `fs.data_dir(name: text)` | text | The data directory of an app, such as for its settings. Created if it doesn't exist. Requires fs. |
| `fs.temp_dir()` | text | The directory for temporary files. Requires fs. |
| `fs.temp_file(prefix: text?)` | text | Create a new, empty temporary file and return its path. Requires fs. |

## time

| Call | Returns | Description |
| --- | --- | --- |
| `time.now_ms()` | int | Milliseconds since the Unix epoch. Requires clock. |
| `time.now_iso()` | text | The current time as RFC 3339 text in UTC. Requires clock. |
| `time.format(unix_ms: int, pattern: text)` | text | Format a Unix time in UTC with a pattern such as `%Y-%m-%d %H:%M`. Requires clock. |
| `time.parse_iso(iso: text)` | int | Read RFC 3339 text as milliseconds since the Unix epoch. Requires clock. |
| `time.instant_ns()` | int | A monotonic reading in nanoseconds, for measuring durations. Requires clock. |
| `time.elapsed_ms(start_ns: int)` | float | Milliseconds since a reading from `time.instant_ns`. Requires clock. |
| `time.sleep_ms(ms: int)` | unit | Block the whole program for a number of milliseconds. `await 200ms` doesn't block. Requires clock. |

## log

| Call | Returns | Description |
| --- | --- | --- |
| `log.info(value: dynamic)` | unit | Writes a line with the prefix `[info]`. |
| `log.warn(value: dynamic)` | unit | Writes a line with the prefix `[warn]`. |
| `log.error(value: dynamic)` | unit | Writes a line with the prefix `[error]`. |
