# TRMNL app

Open **TRMNL** from Mintley Home. The left touch zone goes Home, the center advances the playlist, and the right opens **Settings → TRMNL**. These controls also work in fullscreen.

| Source | Screens | Refresh interval |
| --- | --- | --- |
| Local playlist | PNG or BMP files in `/home/trmnl`, in filename order | Mintley Settings, 15 minutes by default |
| TRMNL Cloud | Your existing TRMNL playlist, schedules, and presentation settings | Next check-in time returned by TRMNL |
| Custom server | A Display API-compatible server you provide | Next check-in time returned by that server |

Local is the default and plays without Wi-Fi. Copy screens into the `trmnl/` directory in the Mintley SFTP workspace. Numbered filenames control their order. Mintley centers the whole slide in the available area and preserves its proportions. Extra space stays white. Mintley displays 16 grayscale levels and retains the current image during failures and schedule-only replies. **Fullscreen** hides the status bar and footer. **Image rotation** turns the image in 90° steps. Both settings persist.

For a 1872 × 1404 slide, the visible bars determine the image size.

| Display mode | Centered slide | Visible bars |
| --- | --- | --- |
| Default | 1653 × 1240 | Status and navigation |
| **Settings → Hide navigation bar** | 1781 × 1336 | Status only |
| **TRMNL → Fullscreen** | 1872 × 1404 | None |

The 96-pixel navigation bar includes its divider. Each label is centered in its third of the screen. The navigation setting applies across Mintley. The black touchbar still works. A clock or signal update only redraws the status strip over the retained slide.

When Cloud or a custom server needs Wi-Fi, the center control becomes **Connect to Wi-Fi**. The current image stays visible if available. The status bar and controls appear temporarily, including in fullscreen. Join a network, then hold center on the Wi-Fi page or choose **Back to app**. The player resumes its schedule and restores your fullscreen preference. Pairing and Cloud settings can open the same Wi-Fi page. For first-time setup, select **Pair with website** yourself after returning.

The [settings service](services.md) saves the source, local interval, background refresh, fullscreen, rotation and custom server URL. A successful website pairing saves the device key and Friendly ID together. Custom servers use their own URL and receive no Cloud credentials. Optional account API credentials last only for the session.

Cloud pairing, account settings and check-ins need Internet access. Custom servers at private IPv4 addresses need Local network access; public IPv4 servers need Internet access and HTTPS. Custom server and custom image URLs must use canonical dotted-decimal IPv4 addresses because the current transport cannot pin a checked DNS result. Redirect destinations are checked before each image download. The local playlist works without either network permission.

Background refresh is off by default. Enabling it requires an **Always allow** background permission; online refresh also needs an **Always allow** grant for its network destination. When a grant is missing during background work, Mintley defers the work without showing a prompt over another app. Manage decisions in app permissions.

Cloud image hostnames supplied by the authenticated TRMNL API are trusted as part of the Cloud protocol, and TLS certificates are verified. Literal private redirect targets require Local network access; loopback, link-local and other special-use literal targets are rejected. The existing transport resolves Cloud image hostnames internally, so it cannot detect a hostname that resolves or rebinds to a local address. Full destination isolation for Cloud CDNs requires a transport that pins a checked address while retaining the TLS hostname.

## Device information

Mintley asks separately before sharing the X’s station MAC address, battery level, voltage and Wi-Fi signal with TRMNL Cloud. Pairing requires the address. An existing playlist can use its saved key with these optional details withheld. Selecting **While open** omits them from background check-ins. A custom server never gets these headers.

To change this later, open **Settings → Apps → Permissions → TRMNL → Device information**. Choose **Ask** to reset the decision. To grant access in advance, select **Choose reading → Cloud pairing and check-ins**, then choose the access level.

Open **Settings → TRMNL → Device information** for the system version, display size, battery and Wi-Fi IPv4 address. The shell supplies these readings locally, including offline status when disconnected. The player adds its source and pairing state. Website pairing enables the playlist. The optional [account sync](#optional-sync) can add a device name, model, reported firmware, Wi-Fi band and last check-in. Opening this page with Cloud selected and Wi-Fi online requests a fresh account reading. Local details stay visible if that request is unavailable or denied.

## Refresh a changed Cloud playlist

Open **TRMNL** from Home or Apps to fetch the current Cloud slide. Returning from TRMNL Settings also checks the current slide when at least 30 seconds have passed since the previous check. Mintley can show the saved slide while it fetches the Cloud copy. When the slide matches and the rotation deadline is still ahead, Mintley keeps that deadline. A newly paired device with no current slide requests its first one. [TRMNL Display API](https://docs.trmnl.com/go/private-api/screens#current-screen)

Tap **Next** in the center of the black touchbar to advance immediately. Scheduled check-ins also advance and pick up playlist edits. After a failed Cloud request or image download, Mintley retries the current slide before advancing again. It downloads the image even when the server reuses the URL and compares the bytes before redrawing. A schedule-only reply keeps the picture.

The Cloud cache has an 8 KiB budget per slide including its nine-byte header. Small slides save their next check-in time. Larger slides stay in RAM through standby and app changes. After a full restart, they need Wi-Fi to reload. Mintley ignores oversized caches from older builds and discards an outdated cache when the next large slide arrives. Local playlist files are unaffected.

On the X, saving a 305 KiB slide to the wear-levelled FAT volume triggered repeated watchdog warnings during startup. The small cache writes at most 16 logical sectors of slide data and header, with a pause between sectors. FAT metadata and wear levelling can still add physical writes.

For diagnostics, type `^status` on the raw USB console after `exit` from the shell. For example, `MINTLEY TRMNL STATUS cloud current updated 900` shows the source, player state, last check result and seconds until the next deadline. A result of `pending` means no check has completed since startup or a source change. The other results are `updated`, `unchanged`, `held` and `failed`. This command does not request another slide.

## Try it in the emulator

After building the ESP32-S3 image, run `cargo run --locked -- --esp --trmnl-demo` from the workspace. Open **TRMNL** and tap the center zone to advance. The demo serves sample PNGs from a loopback Display API, advances every 30 seconds, and uses temporary virtual flash. Python 3 is required on the same host as the emulator.

## Pair a physical TRMNL X

Connect Wi-Fi, then open **Settings → TRMNL → Source → TRMNL Cloud**.
Choose **Pair with TRMNL → Pair with website** and allow Internet and Device information. Mintley sends the X's factory
station MAC to the setup endpoint and shows the Friendly ID returned by TRMNL.
An X already registered to your account keeps its existing identity. There is
no need to create a BYOD device or delete the original device.

The [hardware identity driver](../src/drivers/esp/identity.rs) reads the ESP32-S3
station address directly, as [stock firmware does](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/src/device_id.cpp).
This works even when the C5 handles 5 GHz. If TRMNL does not recognize the
address, the app shows that result and keeps any saved pairing. Only a
successful lookup and save can supply a new Friendly ID.

Once linked, **Settings → TRMNL → Device pairing** shows the saved Friendly ID and pairing state even offline. **Paired** means the device saved its credentials. A Cloud reply requesting registration shows **Finish setup on TRMNL**. Optional account sync is separate from the playlist connection.

## Use TRMNL Cloud special functions

Open **TRMNL** from the launcher. Tap the right end of the touchbar for **Settings**, then choose **Special functions**. This menu appears in the paired Cloud player. The system Settings app only manages preferences.

| Action | Result |
| --- | --- |
| Identify | Shows the Cloud identification screen. For an Identify reply without an image, Mintley shows the saved Friendly ID. |
| Restart playlist | Requests the first playlist screen. |
| Guest mode | Requests the screen and duration configured on TRMNL. The site can return Identify when no guest screen is configured. |
| Send to me | Asks TRMNL to email the current screen to the account address. The confirmation defaults to **Cancel**. |

An offline action opens Wi-Fi settings. After reconnecting, select the action again. Each selection requests one [X special function](https://help.trmnl.com/en/articles/9672080-special-functions). Scheduled check-ins and retries never repeat that request. If an email request times out, check your inbox before sending again.

Mintley follows the X's [request headers](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/lib/trmnl/src/api-client/request_headers.cpp) and [display response handling](https://github.com/usetrmnl/trmnl-firmware/blob/4ffa33acbe317e559aa50ee505ffa5fe4ed0272d/src/display_session.cpp). The response field `special_function` describes a preference. Only `action` acknowledges an operation. Website commands never trigger device resets or firmware updates.

### Test Identify from the website

Connect the paired X to Wi-Fi, open the **TRMNL** app with **TRMNL Cloud** selected and click **Identify** on the website. Leave the player open until its next [display check-in](https://trmnl.com/api-docs), or tap **Next** on the center of the touchbar to check now. **Next** can advance the playlist.

If TRMNL replies with `"action":"identify"`, the player shows the identification image. When the image is missing or fails to load, the player can show the saved Friendly ID instead. The request cannot wake a sleeping X. Background refresh can receive a response while another app is open. It leaves that app on screen, and a later check-in can replace the identification screen.

## Pair a separate device on TRMNL.com

1. Claim a BYOD device on TRMNL. Use the Friendly ID supplied by the claim in the website's **Add new device** dialog. Stock firmware calls `GET /api/setup` with its MAC to retrieve the Friendly ID and device API key after TRMNL knows the device. [Claim a device](https://trmnl.com/claim-a-device) · [TRMNL BYOD setup](https://docs.trmnl.com/go/diy/byod)
2. Launch the normal simulator with `cargo run --locked -- --esp --wifi`. Select **Settings → TRMNL → Source → TRMNL Cloud**, then open **Pair with TRMNL** from the TRMNL settings menu.
3. If the address says **Not shared**, allow [Device information](#device-information) and reopen the pairing page. On the website, open the new BYOD device's **Developer Perks** and enter the simulator's **Device MAC address** in the BYOD MAC field. Return to Mintley and select **Pair with website**. Mintley calls the official setup endpoint and shows the returned Friendly ID after saving the key.
4. Open **TRMNL** on Mintley Home. Close the emulator normally to save virtual flash. Keep the same `MINTLEY_ESP_STATE` path or the default `.mintley/esp32s3.nvs.bin` between launches. The stored MAC, Friendly ID, and device key are reused.

The virtual flash contains the device key. Keep it private. The simulator demo uses different, temporary flash.

## Optional sync

As an alternative to pairing, Mintley can load a device key from its launch environment and save it to virtual flash. Optional Account API credentials remain in memory. The launcher forwards these values over its private stdin pipe. Keep tokens out of command arguments and logs.

| Variable | Purpose |
| --- | --- |
| `MINTLEY_TRMNL_DEVICE_TOKEN` | Device API key for the Cloud playlist |
| `MINTLEY_TRMNL_ACCOUNT_TOKEN` | Optional Account API key with `read` and `devices` access, limited to your device |
| `MINTLEY_TRMNL_DEVICE_ID` | Numeric Account API device ID. Use the same device as the playlist key. |
| `MINTLEY_TRMNL_SERVER` | Custom server base URL. Use HTTPS or trusted LAN HTTP, which carries no credentials. |
| `MINTLEY_TRMNL_SOURCE` | Optional startup selection of `local`, `cloud`, or `custom`. You can also switch in Mintley Settings. |

The Cloud player uses the stock `/api/display` endpoint. A check-in advances the server playlist. Use a single active player when using the same device key. TRMNL renders presentation and resolves schedules before sending each image. Mintley reports its own version via `FW-Version`. The website owns how it displays that value under **Current firmware**. Image downloads carry no device or account key. [Display API](https://docs.trmnl.com/go/private-api/screens) · [Firmware reporting](https://help.trmnl.com/en/articles/17434706-firmware-updates)

Cloud check-ins include `Battery-Voltage`, `Percent-Charged`, and `RSSI` when readings are available and the Device information grant is active. On a BYOD test device, set `MINTLEY_SIM_BATTERY_MV=3900` and optionally `MINTLEY_SIM_BATTERY=74` in the simulator's launch environment to send those test readings. Setting the percentage alone only changes the simulator's status bar. Local playlists and custom servers receive no Cloud check-in telemetry. [TRMNL firmware measurement headers](https://github.com/usetrmnl/trmnl-firmware/blob/v1.8.18/lib/trmnl/src/api-client/request_headers.cpp)

**Background refresh** is off by default. Turn it on in **Settings → TRMNL** to let the player check in while Home or another app is open. The service uses the server's next interval and pauses during Mintley sleep. The cached image appears when TRMNL is reopened. The app uses the Wi-Fi connection supplied by the OS.

With the optional account key, **Settings → TRMNL → Refresh rate** reads the device's default interval when the page opens. Selecting a preset sends a PATCH containing only `refresh_interval`. Mintley reports **Saved** after the API confirms the value. The next interval returned by the Display API can differ from this default during schedule and sleep windows. The device information page can show the account's device name, model, reported firmware, Wi-Fi band, and last hardware check-in. Guest mode configuration, mirroring, and other account-editing controls remain on TRMNL's site. [Account API](https://docs.trmnl.com/go/private-api/account) · [Device settings schema](https://trmnl.com/api-docs)

## Presentation settings

Set plugin **Text Scale**, **Theme**, **Font Family**, and **Screen Rotation** on TRMNL.com. TRMNL applies those settings as it generates playlist images. Mintley displays the resulting images. The website's **Screen Refresh** preset also controls aspects of stock rendering and compatibility. Mintley's compositor and display backend choose their own e-paper refresh. The local **Image rotation** setting turns the received image independently for any source. [TRMNL playlist presentation](https://help.trmnl.com/en/articles/17434699-playlists) · [TRMNL portrait mode](https://help.trmnl.com/en/articles/11396258-portrait-mode) · [TRMNL themes](https://help.trmnl.com/en/articles/17569404-themes)

## App settings and status bar

A built-in app can register a Settings entry with `AppId::settings_title`. TRMNL registers Source, Refresh rate, Fullscreen, Background refresh, Image rotation, Pair with TRMNL for Cloud, and Device information. The sideloaded Wasm ABI supports notifications. Settings registration currently applies to built-in apps. [App platform](app-platform.md)

The status bar shows local time, Wi-Fi signal, and battery percentage when there is a reading. The Wi-Fi icon uses the measured signal strength when available. The simulator defaults to 100%. For a different reading in the ESP emulator, set `MINTLEY_SIM_BATTERY` when launching it. The [X clock](hardware.md#operation) syncs over Wi-Fi and defaults to Stockholm time. The ESP emulator inherits the launcher's UTC offset. The real-board gauge reader is behind the `trmnl-x` build feature and needs verification on the physical board. The preview updates the clock by the minute while awake.

## Mintley update service

Mintley releases need a separate, optional update feed keyed by board revision and release channel. A signed manifest should identify the target, version, image URL, byte length, and digest. The downloader should verify the manifest against a trusted release key and verify the image before writing it. Automatic installation needs an inactive OTA slot, a boot health check, and tested rollback. The current factory-only flash layout has no automatic updater. The TRMNL app consumes display content and leaves firmware reset and update fields alone.
