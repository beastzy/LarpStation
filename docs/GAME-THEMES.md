# Game theme music

Highlight a game on Home for 800 ms to hear its theme. The default crossfade lasts 1.5 seconds. The current music continues during quick navigation. Games without a matching track use Home music. The Control Center lowers both sources and launching a game fades the music out.

## Choose a track

1. Put a track in your Music folder. PS5-WC uses the desktop's XDG Music directory and falls back to `~/Music`.
2. Select the game on Home or in Game Library, open Options, and choose **Change Theme Music**.
3. Select a track with the D-pad and Confirm. Choose **Home Music** to disable that game's theme, or **Automatic** to restore matching.

The picker lists local tracks from Music, installed Steam soundtracks and the PS5-WC music directory. It also checks the selected game's Music, OST and soundtrack folders. Supported extensions include Ogg, Opus, FLAC, MP3, WAV, M4A and AAC. Actual decoding depends on the installed FFmpeg build.

## Set up automatic matching

Put a track named after the Steam AppID in `$XDG_DATA_HOME/ps5-wc/music/steam/`. For example, the default location for a Silksong theme is `~/.local/share/ps5-wc/music/steam/1030300.ogg`. PS5-WC reads the original file in place. A manually selected track or an explicit Home Music choice takes precedence.

Automatic discovery also checks Steam libraries, including additional drives and Flatpak Steam installations. It matches album folders by game title, including suffixes such as OST and Original Soundtrack. A folder such as `~/Music/Example Game OST/` can contain `01 Main Theme.flac`. Title themes rank above menu music and numbered opening tracks. Use the picker to correct a match. Packed game archives are left alone.

Open **Settings → Sound → Game Theme Music** to change theme volume, crossfade time, discovery and cache size. **Manage Game Themes** lists installed games. Choose **Rescan Music** after adding files to retry missing or invalid tracks. The Home Music slider controls the overall music level. Sound effects and game audio remain independent.

## Optional online sources

Go to **Settings → Sound → Game Theme Music**. Keep **Automatic Theme Discovery** on, then use Left or Right on **Online Sources**.

- **Off** keeps matching local. This is the default.
- **My links only** uses direct HTTPS audio links you provide. Existing online users retain this setting.
- **Links + Search** also searches YouTube with [yt-dlp](https://github.com/yt-dlp/yt-dlp) when a game has no local match or supplied link. Use this only for tracks you have permission to download.

When you pause on a Steam game on Home for 800 ms, search sends its normalized title and the words `main theme OST` to YouTube. Library scans and quick scrolling do not trigger searches. The worker checks up to ten results for a matching title and theme, filters out trailers, gameplay, covers and long loops, then tries up to two audio streams. Moving away cancels the search. No AI, cookies or API key are required.

The first lookup can take several seconds. Home music plays while you wait. Keep the source setting enabled to reuse cached previews offline. **Manage Game Themes** shows each game's status. If no good result turns up, choose a local file under **Change Theme Music** or supply a direct link. Use **Rescan Music** to retry. If the status says **Install yt-dlp**, install a current version on your PATH or in `~/.local/bin`.

To supply your own links, map Steam AppIDs to public HTTPS audio files without credentials in `~/.local/share/ps5-wc/music/sources.json` (or the corresponding XDG data directory). Replace the example URL with an authorized link, then rescan.

```json
{
  "1030300": "https://example.org/authorized-theme.ogg"
}
```

Each audio download is limited to 32 MiB and 18 seconds. PS5-WC keeps only the processed preview. Choosing **Home Music** for an individual game disables matching for that game.

## Storage and troubleshooting

PS5-WC prepares up to 60 seconds of stereo audio with loudness normalization and a blended loop. The background worker prioritizes the Home row. First playback may take longer while a preview is prepared. FFmpeg with the libvorbis encoder, libsndfile with Ogg support, and the standard Linux nice and timeout utilities are required for preview creation and playback.

Generated previews use `$XDG_CACHE_HOME/ps5-wc/game-themes/` (normally `~/.cache/ps5-wc/game-themes/`). The default limit is 256 MiB. **Clear Theme Cache** requires confirmation and leaves original tracks and choices intact. Settings and per-game selections live in `state/game-themes.json` in the installation. Missing tracks fall back to Home music. Check both volume sliders, verify your source plays, and rescan to retry a failed download.

## Optional artwork

Artwork is independent of music. To enable [SteamGridDB](https://www.steamgriddb.com/api/v2), place your own API key alone in `$XDG_CONFIG_HOME/ps5-wc/steamgriddb.key` (normally `~/.config/ps5-wc/steamgriddb.key`) with owner-only permissions. Restart PS5-WC. This sends Steam AppIDs for missing Home covers, banners and logos to SteamGridDB. Downloaded artwork goes to `$XDG_CACHE_HOME/ps5-wc/steamgriddb/`. Remove the key and restart to stop requests. No key is included.
