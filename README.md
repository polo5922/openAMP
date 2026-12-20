# OpenHamp

Simulateur d'ampli guitare temps réel en Rust, pour Windows. Le son passe de la
carte son au traitement et revient en quelques millisecondes.

Chaîne : entrée → accordeur → noise gate → compresseur → overdrive → ampli
(intégré ou capture NAM) → baffle (IR) → égaliseur → chorus → delay →
réverbération → limiteur → sortie.

## Latence

- Pilote ASIO, bloc de 64 échantillons à 48 kHz : 1,33 ms par bloc.
- Traitement : 7 échantillons de retard (0,15 ms) avec l'ampli intégré.
- Mesuré avec une Focusrite USB : le pilote annonce 3,9 ms en entrée et 3,9 ms en
  sortie, soit environ 7,8 ms aller-retour.
- Charge processeur sur Ryzen 5 3600 : 2 à 3 % en moyenne, toute la chaîne allumée.

Le thread audio n'alloue pas de mémoire, ne prend aucun verrou et ne lit aucun
fichier : un test le vérifie.

## Installer et compiler

Il faut Rust (msvc), les Build Tools Visual Studio 2022 avec C++ et LLVM :

```powershell
winget install LLVM.LLVM
```

Le SDK ASIO de Steinberg ne peut pas être redistribué. Ce script le télécharge
dans `third_party/` et écrit `.cargo/config.toml` :

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-asio.ps1
```

Ensuite :

```powershell
cargo run --release -p openhamp-app
```

### Installer sur l'ordinateur

Le script copie l'app dans `%LOCALAPPDATA%\Programs\OpenHamp` et crée un raccourci
sur le Bureau et dans le menu Démarrer. Il ne demande pas de droits administrateur.
Ferme OpenHamp avant de réinstaller.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Build
```

L'icône est dessinée par `assets/make_icon.py` (Python avec Pillow).

## Utiliser

1. Au premier lancement, la fenêtre « Réglages audio » s'ouvre. Choisis ASIO, ta
   carte, l'entrée où la guitare est branchée, puis « Démarrer le son ».
   Ensuite, le son redémarre tout seul à chaque lancement.
2. L'écran est en trois parties : les pédales à gauche, la planche en bois au
   milieu, les amplis à droite. Les boutons « Pédales » et « Amplis » de la
   barre du haut masquent ou affichent les panneaux latéraux.
3. Sur la planche, le câble de la guitare part du bloc GUITARE et va jusqu'à la
   SORTIE. L'ordre des appareils est celui des câbles : glisse depuis une prise
   pour brancher, ou tire un câble existant pour le débrancher. Tant que la
   chaîne n'arrive pas à la SORTIE, le son est coupé.
4. Clic droit sur le câble de la guitare (ou sur le bloc GUITARE) : choix de
   l'entrée de la carte et du niveau. Clic droit sur un appareil : ses options
   et « Retirer du pédalier ». Clic droit sur un câble : « Débrancher ».
5. Molette ou pincement du pavé tactile : zoom. Glisser le fond : déplacer.
   Double-clic, ou le bouton « Tout » en bas à droite : voir tout le pédalier.
   Les boutons − et + zooment aussi, et le pourcentage revient à 100 %.
6. Une pédale s'ajoute en la glissant depuis le panneau de gauche, ou avec
   « Ajouter au pédalier ». Chaque fiche explique l'effet et chaque bouton.
7. Les boutons se règlent en glissant vers le haut ou le bas. Maj donne un réglage
   fin, un double-clic revient à la valeur par défaut, et le survol explique le
   réglage. Le gros interrupteur au pied allume ou éteint la pédale.
8. L'accordeur affiche la corde la plus proche (E A D G B E, de la 6e à la 1re)
   et coupe la sortie tant qu'il est allumé.
9. Le panneau de droite décrit chaque ampli (style, son, usages). « Brancher cet
   ampli » le met sur la planche. Pour un ampli capturé, choisis « Capture NAM »
   puis charge un fichier `.nam`. La capture doit avoir la même fréquence que la
   carte, souvent 48 kHz. Les réglages Entrée et Sortie de l'ampli ajustent le
   niveau qui entre dans l'ampli et celui qui en sort.
10. Pour un baffle, « Charger une IR .wav ». Si la capture NAM contient déjà le
   baffle, éteins le bloc Baffle.
11. Les presets gardent les réglages, la planche (appareils, positions, câbles)
   et les chemins de la capture et de l'IR.

Réglages et presets sont dans `%APPDATA%\OpenHamp`. Au premier lancement, l'app
y ajoute des presets « à la manière de » grands groupes de rock, faits avec
l'ampli intégré : ACDC Rythmique et Solo, Metallica Rythmique, Guns N Roses Solo,
Aerosmith, Led Zeppelin, Pink Floyd Solo, Van Halen, Nirvana, Queen Solo et
Red Hot Chili Peppers Clair. Une nouvelle version n'ajoute que les nouveaux.
Supprimés, ils ne reviennent pas.

Si ça craque, prends un bloc plus grand dans les réglages audio. Le compteur
« craquements » de la barre du haut compte les blocs arrivés en retard.

## Organisation

- `crates/openhamp-dsp` : le moteur, sans carte son ni interface. Il pourra servir
  plus tard pour un plugin.
- `crates/openhamp-audio` : la liaison ASIO et WASAPI, avec cpal.
- `crates/openhamp-app` : l'interface (egui), les réglages et les presets.

Vérifications :

```powershell
cargo test --release -p openhamp-dsp -p openhamp-audio -- --test-threads=1
```

```powershell
cargo run --release -p openhamp-audio --example stability -- 20 64
```

## Licence

GPL v3 (voir `LICENSE`). ASIO est une marque de Steinberg Media Technologies GmbH.
