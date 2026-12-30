Swaraq Lite
===========

Offline dictation for Hindi, Marathi and Urdu: hold a shortcut, speak, let go, and the text is typed
where you were working.

Install (no root needed):

    ./install.sh
    swaraq-lite setup       # downloads the ~32 MB language pack, asks your desktop for permissions

Remove:

    ./uninstall.sh

Needs: a Linux desktop session (GNOME on Wayland is the tested one) and the ALSA sound library
(libasound2 on Debian/Ubuntu, alsa-lib on Fedora). `swaraq-lite doctor` checks the rest.

Licences and credits: share/doc/swaraq-lite/NOTICE.txt
