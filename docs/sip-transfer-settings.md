# Transfer permissions

An extension can request a transfer.
A trunk can't request one.
The server uses the authenticated extension and the number on the transfer request to select a [route](phone-settings.md).
An outside destination needs an explicit route for the transferring extension.
The displayed caller number grants no permission.

The server keeps the call's starting settings through a reload.
The phone receives progress while the transfer is pending.
See [transfer and recovery](blind-transfer.md) for the conditions that let a phone resume a held call.
