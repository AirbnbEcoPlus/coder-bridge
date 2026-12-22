# Coder Bridge

![CI](https://github.com/AirbnbEcoPlus/coder-bridge/actions/workflows/ci.yml/badge.svg)

Application desktop (Tauri v2 + Rust) qui expose un appareil Android local — **téléphone USB**, **émulateur Waydroid** ou **appareil en débogage sans fil** — à un **workspace Coder distant**, sans partage de câble ni `adb tcpip`.

L'appareil apparaît dans le workspace comme un appareil ADB normal : `adb devices`, `scrcpy`, `logcat`, Gradle et Android Studio le voient directement. Waydroid est détecté automatiquement et connecté au serveur adb local sans téléphone USB branché. Un appareil en débogage sans fil (Android 11+) peut être appairé (`adb pair`) puis connecté (`adb connect`) depuis l'application, avec découverte mDNS des services à proximité.

![Interface de Coder Bridge](docs/ui.png)

## Fonctionnement

```text
        machine locale                         workspace Coder
┌──────────────────────────────┐      ┌──────────────────────────────┐
│ téléphone USB / Waydroid     │      │  sshd                        │
│    │ adb                     │      │   │ 127.0.0.1:5037 (ou repli)│
│ serveur adb 127.0.0.1:5037   │◄─────┼───┘                          │
└──────────────────────────────┘  -R  │  adb client → adb devices    │
                                      └──────────────────────────────┘
```

1. Le serveur adb local détient le téléphone USB ou Waydroid (`adb connect <IP>:5555`).
2. `coder ssh -R <port>:127.0.0.1:5037 <workspace>` ouvre un tunnel inverse.
3. Dans le workspace, le client adb trouve un serveur adb sur ce port : il voit l'appareil.
4. Un script de supervision côté workspace renvoie la liste des appareils toutes les 5 s ; l'application passe en **Connecté** quand le serial attendu y figure vraiment.
5. Les redirections `adb forward` créées sur la machine locale (VM Service de Flutter, scrcpy…) sont automatiquement répercutées dans le workspace : le port est réécouté sur `127.0.0.1` côté workspace et retiré quand la redirection disparaît.
6. Les redirections `adb reverse` sont miroitées dans l'autre sens : le serveur adb local diale `127.0.0.1:<port>` sur la machine locale, et un tunnel `coder ssh -L <port>:127.0.0.1:<port>` remet la connexion au service qui écoute sur le même port dans le workspace. Désactivable via le réglage « Miroiter les redirections adb reverse ».

Conséquences : aucun effet de bord sur le téléphone (pas de mode tcpip persistant), et un état « connecté » vérifié plutôt que supposé.

L'onglet **Outils** (quand le pont est prêt) utilise l'adb local pour les actions locales sur l'appareil : logcat en direct avec filtres, capture d'écran, commandes `adb shell` rapides, installation d'APK et lancement de `scrcpy -s <serial>`.

## Prérequis

- Linux (X11 ou Wayland), WebKitGTK 4.1
- `adb` local (`android-tools-adb`)
- CLI `coder` connecté (`coder login`)
- Pour Waydroid : une session démarrée (`waydroid session start`) ; l'application résout l'IP du conteneur et lance `adb connect <IP>:5555` elle-même
- `adb` **dans le workspace** (même version de protocole que le local)
- Règles udev Android si `adb` renvoie `no permissions`

### Règles udev (Linux)

```bash
sudo tee /etc/udev/rules.d/51-android.rules >/dev/null <<'EOF'
SUBSYSTEM=="usb", ATTR{idVendor}=="18d1", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="04e8", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="2717", MODE="0666", GROUP="plugdev"
SUBSYSTEM=="usb", ATTR{idVendor}=="22b8", MODE="0666", GROUP="plugdev"
EOF
sudo udevadm control --reload-rules && sudo udevadm trigger
```

Ajoute le `idVendor` de ton téléphone (`lsusb`) si besoin, puis débranche/rebranche.

## Installation

### Paquets préconstruits

Chaque tag `v*` déclenche `.github/workflows/release.yml`, qui construit et publie une release GitHub avec trois formats :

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

Le RPM déclare ses dépendances par **sonames** (`libwebkit2gtk-4.1.so.0`, `libgtk-3.so.0`, `libayatana-appindicator3.so.1`), pas par noms de paquets Fedora : `zypper` pointe donc le paquet manquant, et l'installation est valable sur openSUSE comme sur Fedora. L'AppImage embarque WebKitGTK 4.1, GTK 3 et libayatana-appindicator : elle ne dépend que de la glibc. Les binaires sont construits sur Ubuntu 22.04, donc **glibc ≥ 2.35** (`ldd --version`) ; AppImage nécessite `libfuse2`, sinon lancez-le avec `--appimage-extract-and-run`. Sur une distribution plus ancienne que cette limite, compilez depuis les sources. Chaque release contient un `SHA256SUMS`.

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

Le workflow Release construit les trois formats et publie la release (marquée *prerelease* si le tag contient un `-`). Lancement manuel possible depuis l'onglet Actions → Release → Run workflow, avec une version optionnelle (par défaut celle de `src-tauri/tauri.conf.json`).

### Développement

```bash
npm install
npm run tauri dev      # fenêtre + HMR
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

## Utilisation

1. Branche le téléphone avec le débogage USB activé et accepte la popup d'autorisation — **ou** démarre Waydroid (`waydroid session start`), sans USB nécessaire — **ou** ajoute un appareil réseau depuis la section « Appareils » (IP + port, avec appairage `adb pair` si nécessaire).
2. Choisis l'appareil (USB, Waydroid ou réseau) et un workspace `running`.
3. **Connecter le tunnel ADB** : l'état passe par *Détection appareil → Préparation → Tunnel actif → Connecté*.
4. Fermer la fenêtre réduit l'application dans la barre système : le tunnel reste actif. **Quitter** depuis le menu de la barre système ferme le tunnel et les processus.
5. L'onglet **Outils** donne accès au logcat, à la capture d'écran, aux commandes shell et à l'installation d'APK ; scrcpy peut être lancé depuis l'app (binaire `scrcpy` requis sur ce poste).

Dans le workspace : `adb devices` doit lister le serial. Si le port 5037 était occupé, l'application se replie sur un port libre et affiche la commande à utiliser (`adb -P <port> devices`) ; pour les outils comme Flutter, exporte plutôt `ANDROID_ADB_SERVER_PORT=<port>` dans le workspace.

## Dépannage

| Symptôme | Cause probable | Action |
| --- | --- | --- |
| `no permissions` | règles udev manquantes | section udev ci-dessus |
| État `unauthorized` | popup USB non acceptée | déverrouille le téléphone, rebranche, accepte |
| `adb introuvable` | paquet absent | `sudo apt install android-tools-adb` |
| `adb absent du workspace` | outillage manquant côté workspace | `sudo apt install android-tools-adb` dans le workspace |
| Waydroid absent de la liste | session arrêtée ou adb non joignable | `waydroid status`, `waydroid session start`, puis vérifie `adb connect <IP>:5555` |
| `versions adb incompatibles` | client plus récent que le serveur | aligne les versions local/distant |
| `remote port forwarding failed` | redirection refusée ou port pris | vérifie `AllowTcpForwarding` côté sshd, relance |
| `workspace n'est pas démarré` | build arrêté | démarre-le depuis le dashboard Coder |
| `le téléphone n'apparaît pas après 45 s` | adb distant bloqué | `adb -P <port> devices` dans le workspace, regarde la console |
| `VM Service: Connection refused` (Flutter) | port `adb forward` non répercuté ou miroir en échec | vérifie la ligne `miroir` dans la console ; au besoin relance le pont puis `flutter run` |
| Flutter ne voit pas l'appareil | pont sur un port de repli | `export ANDROID_ADB_SERVER_PORT=<port>` dans le workspace avant `flutter run` |
| `adb pair` échoue | mauvais port ou code expiré | ouvre « Associer l'appareil avec un code » et utilise le port d'appairage (différent du port de connexion) et le code affiché |
| Appareil réseau introuvable après redémarrage | port wireless debugging modifié | réactive le débogage sans fil et utilise « Actualiser » dans les services mDNS ou re-saisis IP:port |
| `adb reverse` ne joint pas le service du workspace | miroir reverse désactivé ou port déjà pris localement | vérifie le réglage « Miroiter les redirections adb reverse » et la liste des redirections dans le pont prêt |
| scrcpy introuvable dans Outils | binaire absent localement | installe `scrcpy` sur ce poste (paquet `scrcpy`) |

Les avertissements `version mismatch` du CLI `coder` sont ignorés : seul le flux SSH compte.

## Limites connues

- Le tunnel expose **tout le serveur adb local** : tous les appareils USB, Waydroid et réseau connectés apparaissent dans le workspace (le filtrage par serveur adb n'existe pas). Seuls les appareils réseau explicitement ajoutés sont listés dans l'app ; les autres émulateurs et transports TCP restent filtrés.
- Un miroir `adb reverse` route le téléphone vers le service du **workspace** sur le même port ; si le service visé tourne sur la machine locale, désactive le miroir reverse (le tunnel `ssh -L` échoue de toute façon si le port local est déjà occupé).
- Les versions de protocole adb locale et distante doivent être identiques, sinon le client distant tue le serveur qu'il trouve sur le tunnel.
- Le shell distant doit fournir `bash` et `adb`.
- Linux uniquement pour l'instant (le joint de processus et les chemins de paquets sont spécifiques).

## Structure

```text
src/                   frontend React (IPC `invoke` + événements)
src-tauri/src/
  adb_local.rs         `adb devices -l`, parsing, `adb connect`, version de protocole
  waydroid.rs          détection de Waydroid et résolution de son IP
  coder_cli.rs         `coder list`, préflight, spawn du tunnel -R
  manager.rs           machine à états, pipeline, supervision, logs
  monitor.rs           bouclage 2 s (USB perdu, auto-connexion)
  tray.rs              barre système et menu
  settings.rs          préférences persistées (auto-connexion, miroir reverse, appareils réseau)
  tools.rs             outils locaux : logcat, capture, shell, APK, scrcpy
  commands.rs          commandes IPC
```

## Licence

MIT — voir [LICENSE](LICENSE).
