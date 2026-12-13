# Prepare music for playback

The Rust storage adapter can prepare a catalog of audio files for an embedded server.
Use `MusicOnHold::from_directories` with pairs of class names and relative directory names.
Use `StoragePort::prepare_music` to check the catalog and `StoragePort::play_music` to start a class or resume at a saved cursor.
A phone can hold and resume an ordinary call without a music catalog.
The standalone server has no music settings in `rusterisk.toml`.

The project profile admits 32 classes, 79-byte class names, and 255-byte directories.
Class names use the existing ASCII configuration-name syntax.
Directories contain only nonempty normal relative components separated by `/`.
The parser refuses absolute paths, colons, backslashes, `.` components, and `..` components.
Each component follows a cross-platform filename profile derived from [Microsoft's Naming Conventions](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file#naming-conventions).
The profile rejects reserved characters, device basenames including extensions and the superscript `COM` and `LPT` forms, and trailing ASCII spaces or periods.
Leading periods, internal spaces, and Unicode names without excluded characters remain valid.
The limits and relative paths are project policy.
The loader sorts tracks by filename.
Catalog errors identify the position of the supplied directory in the list.

## Audio assets

Class directories resolve beneath the storage worker's data directory.
The loader ignores hidden files, subdirectories, and extensions other than lowercase `.wav`.
Symbolic links and Windows reparse points fail validation, including ignored entries.
Names that differ only by ASCII case also fail validation.
Every class needs at least one nonempty audio file.

The loader accepts mono, signed 16-bit little-endian pulse-code modulation in `.wav` files.
Files require the canonical 44-byte header with no extra chunks.
Supported sample rates are 8,000, 12,000, 16,000, 24,000, 32,000, 44,100, and 48,000 Hz.
The loader decodes every file before admitting the catalog.
Project limits are 64 files per class, 256 file references across classes, and 512 visited directory entries, including ignored entries.
A file can occupy at most 16 MiB, and all file references can total at most 64 MiB, including headers.
Each class reference counts toward the total file and byte limits.

The [catalog decision](adr/prepare-bounded-music-catalogs-before-publication.md) records the bounds and metadata checks.
