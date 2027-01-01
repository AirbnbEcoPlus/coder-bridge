# Coder Bridge

![CI](https://github.com/AirbnbEcoPlus/coder-bridge/actions/workflows/ci.yml/badge.svg)

Coder Bridge est une application de bureau (Tauri v2, Rust + React) qui expose un appareil Android local à un workspace Coder distant à travers un tunnel SSH inverse. L'appareil apparaît dans le workspace comme un appareil ADB standard et reste utilisable avec `adb`, `scrcpy`, `logcat`, Gradle et Android Studio, sans partage de câble ni `adb tcpip`.

Plateformes prises en charge : Linux (X11/Wayland) et Windows 10/11 x64.

Sources prises en charge :

- téléphone Android connecté en USB ;
- session Waydroid locale, détectée et connectée automatiquement (**Linux uniquement**) ;
- appareil en débogage sans fil (Android 11+), avec appairage `adb pair` et découverte mDNS des services à proximité.

![Interface de Coder Bridge](docs/ui.png)

## Fonctionnalités

- Tunnel ADB inverse entre le serveur adb local et le workspace Coder.
- Détection du téléphone USB, de Waydroid et des appareils en débogage sans fil.
- Miroir automatique des redirections `adb forward` créées côté local (VM Service Flutter, scrcpy, etc.).
- Miroir optionnel des redirections `adb reverse` vers le service équivalent du workspace.
- État de connexion vérifié en continu : l'application passe à *Connecté* uniquement lorsque le serial attendu est effectivement listé par adb dans le workspace.
- Fonctionnement en barre système : la fermeture de la fenêtre conserve le tunnel actif.
- Notifications système sur la perte du pont et son rétablissement, même fenêtre fermée dans la barre système ; un clic ramène la fenêtre principale. Réglage « Notifications système » activé par défaut.
- Panneau **Outils** : logcat en direct avec filtres, capture d'écran, commandes `adb shell`, installation d'APK et lancement de `scrcpy`.

## Fonctionnement

```text
Poste local                              Workspace Coder
┌──────────────────────────────┐         ┌──────────────────────────────┐
│ Appareil Android             │         │ sshd                         │
│ (USB, Waydroid ou réseau)    │         │   │ 127.0.0.1:5037 (ou repli)│
│   │ adb                      │         │   └─ client adb              │
│ Serveur adb 127.0.0.1:5037   │◄────────┼── tunnel SSH inverse (-R)    │
└──────────────────────────────┘         └──────────────────────────────┘
```

1. Le serveur adb local expose l'appareil Android (USB, Waydroid via `adb connect <IP>:5555`, ou appareil réseau).
2. `coder ssh -R <port>:127.0.0.1:5037 <workspace>` ouvre un tunnel inverse vers le workspace.
3. Dans le workspace, le client adb se connecte à ce port et voit l'appareil.
4. Un script de supervision côté workspace renvoie la liste des appareils toutes les 5 s. L'application confirme l'état *Connecté* lorsque le serial attendu y figure.
5. Les redirections `adb forward` créées localement sont répercutées dans le workspace : le port est réécouté sur `127.0.0.1` côté workspace, puis retiré lorsque la redirection disparaît.
6. Les redirections `adb reverse` sont miroitées en sens inverse : le serveur adb local se connecte à `127.0.0.1:<port>` en local, et un tunnel `coder ssh -L <port>:127.0.0.1:<port>` transmet la connexion au service qui écoute sur le même port dans le workspace. Cette fonctionnalité se désactive dans les réglages (« Miroiter les redirections adb reverse »).

Le téléphone n'est pas modifié : aucun mode tcpip persistant n'est activé. L'état *Connecté* reflète la présence effective du serial dans le workspace.

L'onglet **Outils**, disponible lorsque le pont est prêt, utilise l'adb local pour les actions sur l'appareil : logcat, capture d'écran, commandes shell, installation d'APK et lancement de `scrcpy -s <serial>`.

## Prérequis

- `adb` local (Android platform-tools).
- CLI `coder` installé et connecté (`coder login`).
- `adb` dans le workspace, avec la même version de protocole que l'adb local.

### Linux

- Linux (X11 ou Wayland) avec WebKitGTK 4.1.
- `adb` local : paquet `android-tools-adb` (Debian/Ubuntu) ou `android-tools` (Fedora/openSUSE).
- Pour Waydroid : une session démarrée (`waydroid session start`). L'application résout l'IP du conteneur et exécute `adb connect <IP>:5555`.
- Règles udev Android si `adb` renvoie `no permissions`.

### Windows 10/11 x64

- Microsoft Edge WebView2 (préinstallé sur Windows 11 et Windows 10 récent ; sinon installateur *Evergreen*).
- Android platform-tools (`adb`) dans le PATH : `winget install Google.PlatformTools`, ou téléchargement manuel des platform-tools puis ajout du dossier au PATH.
- Pilote USB Android (Google USB Driver selon l'appareil) pour le débogage USB.
- CLI `coder` installé (installateur officiel Coder, ou ajout manuel de son dossier au PATH) puis `coder login`.
- Pour le panneau Outils : `scrcpy` sur le poste local (facultatif) — `winget install Genymobile.scrcpy` ou `scoop install scrcpy`.
- Waydroid n'est pas disponible sous Windows : utilisez un téléphone USB ou un appareil en débogage sans fil.

### Règles udev (Linux)

```bash
sudo tee /etc/udev/rules.d/51-android.rules >/dev/null <<'UDEV'
SUBSYSTEM=="usb", ATTR{idVendor}=="18d1", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="04e8", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2717", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="22b8", MODE="0666", GROUP="plugdev"
UDEV
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Ajoutez l'`idVendor` de votre appareil (`lsusb`) si nécessaire, puis débranchez et rebranchez le câble.

## Installation

Des paquets sont publiés à chaque release : Debian/Ubuntu (`.deb`), Fedora/openSUSE (`.rpm`), AppImage, et pour Windows 10/11 x64 des installateurs NSIS (`.exe`) et MSI.

```bash
# Debian / Ubuntu
sudo apt install ./coder-bridge_*_amd64.deb

# Fedora
sudo dnf install ./coder-bridge-*.x86_64.rpm

# openSUSE (Tumbleweed / Leap)
sudo zypper install libwebkit2gtk-4_1-0 libgtk-3-0 libayatana-appindicator3-1 android-tools
sudo zypper install ./coder-bridge-*.x86_64.rpm

# AppImage (toutes distributions)
chmod +x coder-bridge_*_amd64.AppImage
./coder-bridge_*_amd64.AppImage
```

Sous Windows, téléchargez `coder-bridge_*_x64-setup.exe` (NSIS) ou `coder-bridge_*_x64_en-US.msi` depuis la release GitHub et lancez l'installateur. Les binaires ne sont pas signés : SmartScreen peut afficher un avertissement, cliquez sur « Informations complémentaires » puis « Exécuter quand même ». Vérifiez l'empreinte avec `Get-FileHash <fichier> -Algorithm SHA256` et `SHA256SUMS`.

## Utilisation

1. Connectez un appareil : branchez un téléphone USB avec le débogage USB activé et acceptez la demande d'autorisation, démarrez Waydroid (`waydroid session start`), ou ajoutez un appareil réseau depuis la section « Appareils » (IP et port, avec `adb pair` si nécessaire).
2. Sélectionnez l'appareil (USB, Waydroid ou réseau) et un workspace Coder à l'état `running`.
3. Cliquez sur **Connecter le tunnel ADB**. L'état suit les étapes *Détection appareil → Préparation → Tunnel actif → Connecté*.
4. La fermeture de la fenêtre réduit l'application dans la barre système et le tunnel reste actif. **Quitter** depuis le menu de la barre système ferme le tunnel et les processus.
5. L'onglet **Outils** donne accès au logcat, à la capture d'écran, aux commandes shell et à l'installation d'APK. `scrcpy` peut être lancé depuis l'application si le binaire est installé sur le poste.

Dans le workspace, `adb devices` doit lister le serial. Si le port 5037 est occupé, l'application bascule sur un port libre et affiche la commande correspondante (`adb -P <port> devices`). Pour les outils comme Flutter, définissez plutôt la variable `ANDROID_ADB_SERVER_PORT=<port>` dans le workspace.

## Dépannage

| Symptôme | Cause probable | Action |
| --- | --- | --- |
| `no permissions` (Linux) | Règles udev manquantes | Appliquer la section udev ci-dessus |
| Téléphone non détecté sous Windows | Platform-tools absent du PATH ou pilote USB manquant | `winget install Google.PlatformTools`, vérifier `adb devices` dans un terminal, installer le pilote USB Android |
| État `unauthorized` | Autorisation USB non acceptée | Déverrouiller le téléphone, rebrancher, accepter |
| `adb introuvable` | Paquet absent | Linux : `sudo apt install android-tools-adb` ; Windows : `winget install Google.PlatformTools` ou platform-tools dans le PATH |
| `adb absent du workspace` | Outillage manquant dans le workspace | `sudo apt install android-tools-adb` dans le workspace |
| Waydroid absent de la liste | Session arrêtée, adb injoignable ou plateforme non Linux | Waydroid est Linux uniquement : `waydroid status`, `waydroid session start`, puis `adb connect <IP>:5555` |
| `versions adb incompatibles` | Client plus récent que le serveur | Aligner les versions locale et distante |
| `remote port forwarding failed` | Redirection refusée ou port occupé | Vérifier `AllowTcpForwarding` dans sshd, relancer |
| `workspace n'est pas démarré` | Build arrêté | Démarrer le workspace depuis le tableau de bord Coder |
| `le téléphone n'apparaît pas après 45 s` | adb distant bloqué | `adb -P <port> devices` dans le workspace, consulter la console |
| `VM Service: Connection refused` (Flutter) | Port `adb forward` non répercuté ou miroir en échec | Vérifier la ligne `miroir` dans la console ; relancer le pont puis `flutter run` |
| Flutter ne voit pas l'appareil | Pont établi sur un port de repli | `export ANDROID_ADB_SERVER_PORT=<port>` dans le workspace avant `flutter run` |
| `adb pair` échoue | Port ou code incorrect ou expiré | Ouvrir « Associer l'appareil avec un code » et utiliser le port d'appairage (différent du port de connexion) avec le code affiché |
| Appareil réseau introuvable après redémarrage | Port de débogage sans fil modifié | Réactiver le débogage sans fil, utiliser « Actualiser » dans les services mDNS ou ressaisir IP:port |
| `adb reverse` ne joint pas le service du workspace | Miroir reverse désactivé ou port déjà pris localement | Vérifier le réglage « Miroiter les redirections adb reverse » et la liste des redirections du pont |
| Aucune notification système en cas de perte du pont | Réglage désactivé ou aucun démon de notification | Vérifier le réglage « Notifications système » et le démon de notifications de la session (Linux) |
| scrcpy introuvable dans Outils | Binaire absent localement | Linux : paquet `scrcpy` ; Windows : `winget install Genymobile.scrcpy` ou `scoop install scrcpy` |
| Avertissement SmartScreen au lancement (Windows) | Binaires non signés | « Informations complémentaires » → « Exécuter quand même » ; vérifier `SHA256SUMS` |
| Fenêtre ne s'ouvre pas / vide (Windows) | WebView2 absent | Installer Microsoft Edge WebView2 Runtime (Evergreen) |

Les avertissements `version mismatch` du CLI `coder` sont sans effet sur le pont : seul le flux SSH est utilisé.

## Développement

```bash
npm install
npm run tauri dev      # fenêtre + HMR
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

### Structure du projet

```text
src/                   frontend React (IPC `invoke` + événements)
src-tauri/src/
  adb_local.rs         `adb devices -l`, parsing, `adb connect`, version de protocole
  waydroid.rs          détection de Waydroid et résolution de son IP
  coder_cli.rs         `coder list`, préflight, spawn du tunnel -R
  manager.rs           machine à états, pipeline, supervision, logs
  monitor.rs           boucle de supervision 2 s (USB perdu, auto-connexion)
  tray.rs              barre système et menu
  settings.rs          préférences persistées (auto-connexion, miroir reverse, appareils réseau)
  process.rs           processus enfants et arrêt d'arbre multiplateforme (Unix / taskkill Windows)
  tools.rs             outils locaux : logcat, capture, shell, APK, scrcpy
  commands.rs          commandes IPC
```

## Licence

MIT — voir [LICENSE](LICENSE).
