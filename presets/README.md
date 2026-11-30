# Helmira preset packs

Helmira embeds only **Init**. `Starter Pack/` contains the five existing example
sounds as separate native `.helmira` v3 files. Their synthesis settings are
unchanged; their categories describe the sound instead of its origin.

Copy the entire `Starter Pack` folder into your user preset directory:

- Windows: `%APPDATA%\LX Audiolabs\Helmira\Presets`
- Current non-Windows path: `~/.local/share/LX Audiolabs/Helmira/Presets`

Open the preset browser or click **Neu einlesen**. It scans the directory and
its subfolders (max 8 levels, 512 patches, 1 MiB per file). The full path is
also shown in the browser. Installing a pack is a manual file copy; the plugin
does not download or copy packs automatically.

Choose a category on the left and search preset names on the right. Categories
come from each file's `category` field, independently of its folder. Designer
and relative file path distinguish patches with the same name. Invalid files
are skipped and counted; directory links are not followed.

When saving, choose a category or enter your own. Files with an empty category
appear under **Ohne Kategorie**. Search and category filters do not change the
sound or its save metadata. User saves still go directly into the user preset
directory; saving a same-named sound replaces the file at that location.

`build-local-zip.ps1` creates `Helmira-Starter-Presets-vX.Y.Z.zip` separately
from the platform CLAP zip. Extract it into the user preset directory.

Authoring happens in the plugin. Saves go to the user preset directory. A patch
that should ship is copied into `Starter Pack/` (or a later pack folder). Drafts
may also live in `_wip/`, which is gitignored. Do not put WIP files in factory
or in a shipped pack.
