# Coder Bridge

![CI](https://github.com/AirbnbEcoPlus/coder-bridge/actions/workflows/ci.yml/badge.svg)

Coder Bridge est une application de bureau (Tauri v2, Rust + React) qui expose un appareil Android local à un workspace Coder distant à travers un tunnel SSH inverse. L'appareil apparaît dans le workspace comme un appareil ADB standard et reste utilisable avec `adb`, `scrcpy`, `logcat`, Gradle et Android Studio, sans partage de câble ni `adb tcpip`.

Sources prises en charge :

- téléphone Android connecté en USB ;
- session Waydroid locale, détectée et connectée automatiquement ;
- appareil en débogage sans fil (Android 11+), avec appairage `adb pair` et découverte mDNS des services à proximité.

![Interface de Coder Bridge](docs/ui.png)

## Fonctionnalités

- Tunnel ADB inverse entre le serveur adb local et le workspace Coder.
- Détection du téléphone USB, de Waydroid et des appareils en débogage sans fil.
- Miroir automatique des redirections `adb forward` créées côté local (VM Service Flutter, scrcpy, etc.).
- Miroir optionnel des redirections `adb reverse` vers le service équivalent du workspace.
- État de connexion vérifié en continu : l'application passe à *Connecté* uniquement lorsque le serial attendu est effectivement listé par adb dans le workspace.
- Fonctionnement en barre système : la fermeture de la fenêtre conserve le tunnel actif.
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

- Linux (X11 ou Wayland) avec WebKitGTK 4.1.
- `adb` local (`android-tools-adb`).
- CLI `coder` installé et connecté (`coder login`).
- `adb` dans le workspace, avec la même version de protocole que l'adb local.
- Pour Waydroid : une session démarrée (`waydroid session start`). L'application résout l'IP du conteneur et exécute `adb connect <IP>:5555`.
- Pour le panneau Outils : le binaire `scrcpy` sur le poste local (facultatif).
- Règles udev Android si `adb` renvoie `no permissions`.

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

### Paquets préconstruits

Chaque tag `v*` déclenche le workflow `.github/workflows/release.yml`, qui construit et publie une release GitHub dans trois formats : Debian/Ubuntu, RPM et AppImage.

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

Le RPM déclare ses dépendances par sonames (`libwebkit2gtk-4.1.so.0`, `libgtk-3.so.0`, `libayatana-appindicator3.so.1`) plutôt que par noms de paquets Fedora : `zypper` identifie ainsi précisément le paquet manquant, et l'installation fonctionne sur openSUSE comme sur Fedora.

L'AppImage embarque WebKitGTK 4.1, GTK 3 et libayatana-appindicator ; elle ne dépend que de la glibc. Les binaires sont construits sur Ubuntu 22.04 et nécessitent **glibc ≥ 2.35** (`ldd --version`). L'AppImage requiert `libfuse2` ; à défaut, utilisez `--appimage-extract-and-run`. Sur une distribution plus ancienne, compilez depuis les sources.

Chaque release fournit un fichier `SHA256SUMS` pour vérifier l'intégrité des paquets.

### Depuis les sources

```bash
npm install
npm run tauri build
```

Les paquets sont générés dans `src-tauri/target/release/bundle/` (`deb`, `rpm`, `appimage`).

### Publier une release

```bash
git tag v0.1.0
git push origin v0.1.0
```

Le workflow Release construit les trois formats et publie la release. Un tag contenant un `-` produit une *prerelease*. Le lancement peut aussi être déclenché manuellement depuis l'onglet Actions → Release → Run workflow, avec une version facultative (par défaut, la valeur de `src-tauri/tauri.conf.json`).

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
| `no permissions` | Règles udev manquantes | Appliquer la section udev ci-dessus |
| État `unauthorized` | Autorisation USB non acceptée | Déverrouiller le téléphone, rebrancher, accepter |
| `adb introuvable` | Paquet absent | `sudo apt install android-tools-adb` |
| `adb absent du workspace` | Outillage manquant dans le workspace | `sudo apt install android-tools-adb` dans le workspace |
| Waydroid absent de la liste | Session arrêtée ou adb injoignable | `waydroid status`, `waydroid session start`, puis `adb connect <IP>:5555` |
| `versions adb incompatibles` | Client plus récent que le serveur | Aligner les versions locale et distante |
| `remote port forwarding failed` | Redirection refusée ou port occupé | Vérifier `AllowTcpForwarding` dans sshd, relancer |
| `workspace n'est pas démarré` | Build arrêté | Démarrer le workspace depuis le tableau de bord Coder |
| `le téléphone n'apparaît pas après 45 s` | adb distant bloqué | `adb -P <port> devices` dans le workspace, consulter la console |
| `VM Service: Connection refused` (Flutter) | Port `adb forward` non répercuté ou miroir en échec | Vérifier la ligne `miroir` dans la console ; relancer le pont puis `flutter run` |
| Flutter ne voit pas l'appareil | Pont établi sur un port de repli | `export ANDROID_ADB_SERVER_PORT=<port>` dans le workspace avant `flutter run` |
| `adb pair` échoue | Port ou code incorrect ou expiré | Ouvrir « Associer l'appareil avec un code » et utiliser le port d'appairage (différent du port de connexion) avec le code affiché |
| Appareil réseau introuvable après redémarrage | Port de débogage sans fil modifié | Réactiver le débogage sans fil, utiliser « Actualiser » dans les services mDNS ou ressaisir IP:port |
| `adb reverse` ne joint pas le service du workspace | Miroir reverse désactivé ou port déjà pris localement | Vérifier le réglage « Miroiter les redirections adb reverse » et la liste des redirections du pont |
| scrcpy introuvable dans Outils | Binaire absent localement | Installer `scrcpy` sur le poste (paquet `scrcpy`) |

Les avertissements `version mismatch` du CLI `coder` sont sans effet sur le pont : seul le flux SSH est utilisé.

## Limites connues

- Le tunnel expose l'intégralité du serveur adb local : tous les appareils USB, Waydroid et réseau connectés apparaissent dans le workspace, sans filtrage par serveur adb. Seuls les appareils réseau explicitement ajoutés sont listés dans l'application ; les autres émulateurs et transports TCP restent filtrés.
- Un miroir `adb reverse` achemine le téléphone vers le service du workspace sur le même port. Si le service visé tourne localement, désactivez le miroir reverse (le tunnel `ssh -L` échoue de toute façon lorsque le port local est déjà occupé).
- Les versions de protocole adb locale et distante doivent être identiques ; sinon, le client distant arrête le serveur trouvé sur le tunnel.
- Le shell distant doit fournir `bash` et `adb`.
- Application Linux uniquement (le joint de processus et les chemins de paquets sont spécifiques à Linux).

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
  tools.rs             outils locaux : logcat, capture, shell, APK, scrcpy
  commands.rs          commandes IPC
```

## Licence

MIT — voir [LICENSE](LICENSE).
