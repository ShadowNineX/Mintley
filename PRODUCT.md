# Mintley

<!-- impeccable:product-schema 1 -->

## Platform

Embedded Rust on the TRMNL X, with a matching desktop simulator. Both render the same Slint panel. Impeccable’s web and mobile platform categories do not describe this device.

## Users

People who keep an e-paper display nearby and want to see information from widgets they chose at a glance. They use the touchbar to switch apps or change what stays visible.

## Product purpose

Let the owner decide what the device displays, both at startup and when they return Home. A device can open a dedicated app such as TRMNL at boot while keeping Home, Apps and Settings accessible.

## Operating context

The panel is 1872 by 1404 pixels in landscape, has sixteen grayscale levels and retains its image without refresh. The input surface is a separate three-zone touchbar. The desktop simulator also accepts keyboard input. See [touch controls](docs/touchbar.md) and [hardware](docs/hardware.md).

## Capabilities and constraints

Home supports ordered widgets, including app shortcuts. Each widget keeps its own size when moved. A large clock leads the default layout. Focus is optional. Apps request scoped permissions when needed. Background requests wait for the requester to return to the foreground. Remote administration is opt-in.

## Product principles

- Lead with the owner's chosen information.
- Keep everyday navigation accessible even with an empty Home.
- Preserve the last useful image and avoid unnecessary refreshes.
- Make privileged decisions visibly belong to the OS.
