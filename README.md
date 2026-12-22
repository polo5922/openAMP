<p align="center"><img src="assets/openamp.png" width="96" alt="Icône openAMP"></p>

# openAMP

Simulateur d'ampli guitare temps réel en Rust, pour Windows. Branche ta guitare
sur ta carte son : le son passe par les pédales, l'ampli et le baffle, et revient
en quelques millisecondes (environ 8 ms aller-retour en ASIO).

![openAMP : pédales à gauche, planche au milieu, amplis à droite](docs/board.png)

## Télécharger

Va dans la page [Releases](../../releases/latest) et prends au choix :

- **`openAMP-x.y.z-setup.exe`** : l'installeur. Il ne demande pas de droits
  administrateur et crée les raccourcis du menu Démarrer et, si tu veux, du Bureau.
- **`openAMP-x.y.z-portable.zip`** : l'app seule, à décompresser où tu veux.

Windows 10 ou 11, 64 bits. Une carte son avec pilote ASIO donne la latence la plus
basse. Sinon, l'app passe par WASAPI. L'exe n'est pas signé : au premier
lancement, Windows SmartScreen peut demander « Informations complémentaires »
puis « Exécuter quand même ».

## Ce qu'il y a dedans

- **Trois amplis intégrés** : Azur 65 (clair à l'américaine), Tamise 50 (crunch à
  l'anglaise) et Volcan 100 (lead à fort gain). Tu peux aussi charger une capture
  d'ampli réel au format [Neural Amp Modeler](https://www.neuralampmodeler.com/)
  (`.nam`).
- **Baffle** : un 2×12 intégré, ou ta propre réponse impulsionnelle (IR `.wav`).
- **Pédales** : Tuner, Noise Gate, Compressor, Overdrive, Equalizer, Chorus, Delay
  et Reverb, avec une fiche en français pour chaque effet et chaque bouton.
- **Une planche en bois** où l'on branche les appareils avec des câbles. L'ordre
  des câbles est l'ordre du son. Zoom à la molette ou au pincement.
- **Accordeur** sur les cordes E A D G B E. Il coupe la sortie pendant qu'il est
  allumé.
- **Tablatures Songsterr** dans un bandeau en haut de la fenêtre (bouton
  « Tablature » ou F2), avec une recherche de morceaux intégrée.
- **Micro « openAMP »** dans Windows, pour OBS, Discord ou un enregistreur : ils
  reçoivent le son de l'ampli comme celui d'un micro (bouton « Micro »).
- **Presets « à la manière de »** grands groupes de rock : AC/DC, Metallica,
  Guns N' Roses, Aerosmith, Led Zeppelin, Pink Floyd, Van Halen, Nirvana, Queen et
  Red Hot Chili Peppers.

![Gros plan sur la planche : guitare, accordeur, pédales, ampli, baffle et sortie reliés par des câbles](docs/pedalboard.png)

## Latence

- Pilote ASIO, bloc de 64 échantillons à 48 kHz : 1,33 ms par bloc.
- Traitement : 7 échantillons de retard (0,15 ms) avec l'ampli intégré.
- Mesuré avec une Focusrite USB : le pilote annonce 3,9 ms en entrée et 3,9 ms en
  sortie, soit environ 7,8 ms aller-retour.
- Charge processeur sur Ryzen 5 3600 : 2 à 3 % en moyenne, toute la chaîne allumée.

Le thread audio n'alloue pas de mémoire, ne prend aucun verrou et ne lit aucun
fichier : un test le vérifie.

## Compiler depuis les sources

Il faut Rust (msvc), les Build Tools Visual Studio 2022 avec C++ et LLVM :

```powershell
winget install LLVM.LLVM
```

Le SDK ASIO de Steinberg n'est pas inclus dans le dépôt. Ce script le télécharge
dans `third_party/` et écrit `.cargo/config.toml` :

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-asio.ps1
```

Ensuite :

```powershell
cargo run --release -p openamp-app
```

### Installer sa propre version

Le script copie l'app dans `%LOCALAPPDATA%\Programs\openAMP` et crée un raccourci
sur le Bureau et dans le menu Démarrer. Il ne demande pas de droits administrateur.
Ferme openAMP avant de réinstaller.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Build
```

L'icône est dessinée par `assets/make_icon.py` (Python avec Pillow).

### Construire la release

Il faut [Inno Setup 6](https://jrsoftware.org/isdl.php). Le script écrit
l'installeur et le zip portable dans `dist\`. Il lie le runtime C en statique, si
bien que l'exe tourne sans le redistribuable Visual C++.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package.ps1
```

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

### Micro openAMP (stream, appel, enregistrement)

openAMP ajoute à Windows un micro nommé « openAMP (Micro virtuel) ». Le bouton
« Micro » de la barre du haut y envoie une copie du son traité : il suffit de
choisir ce micro dans OBS, Discord ou un autre logiciel. La latence de la guitare
ne change pas, et une panne du micro ne coupe pas le son.

L'installeur propose de l'ajouter ; avec la version portable, c'est le bouton
« Installer le micro openAMP » des réglages audio. Windows demande une fois
l'accord d'un administrateur, car un micro est un pilote. Les sorties et entrées
par défaut du PC sont conservées. Il faut Windows 10 2004 ou plus récent.
Désinstaller openAMP retire le micro ; pour la version portable, lance
`openAMP.exe --retirer-micro`.

Le pilote est [UnitraMic](https://github.com/unitra-ai/Unitra.Mic.Driver) (licence
MIT), signé par Microsoft et fourni sans modification : voir
[drivers/unitramic](drivers/unitramic/README.md).

Dans l'autre logiciel, coupe la réduction de bruit et l'annulation d'écho. Le
volume de la SORTIE et l'accordeur agissent aussi sur ce micro.

### Tablature

Le bouton « Tablature » (ou F2) ouvre le site [Songsterr](https://www.songsterr.com)
en haut de la fenêtre. On peut agrandir le bandeau en tirant son bord du bas. Le slider à droite du
bandeau règle le volume du lecteur Songsterr, et l'icône du haut coupe ou remet
le son ; le volume est gardé d'une session à l'autre.
Le champ de recherche interroge l'API publique de Songsterr. Un clic sur un
résultat ouvre la tablature sur sa piste de guitare la plus jouée ; les morceaux
grisés n'ont pas de piste de guitare.

C'est le vrai site, dans une vue web Microsoft Edge WebView2, déjà présente sur
Windows 10 et 11. On s'y connecte une fois avec son compte, et la connexion
reste enregistrée dans `%APPDATA%\openAMP\webview`. Avec un abonnement Plus,
la lecture synchronisée, le ralenti et la boucle marchent comme sur le site.
openAMP ne lit ni ne copie le contenu des tablatures. Le son du lecteur
Songsterr passe par la sortie Windows habituelle, pas par ASIO. openAMP n'a aucun lien avec Songsterr.

Réglages et presets sont dans `%APPDATA%\openAMP`. Au premier lancement, l'app
y ajoute des presets « à la manière de » grands groupes de rock, faits avec
l'ampli intégré : ACDC Rythmique et Solo, Metallica Rythmique, Guns N Roses Solo,
Aerosmith, Led Zeppelin, Pink Floyd Solo, Van Halen, Nirvana, Queen Solo et
Red Hot Chili Peppers Clair. Une nouvelle version n'ajoute que les nouveaux.
Supprimés, ils ne reviennent pas. Ces presets s'inspirent du style de ces
groupes ; ils n'ont aucun lien avec eux.

Si ça craque, prends un bloc plus grand dans les réglages audio. Le compteur
« craquements » de la barre du haut compte les blocs arrivés en retard.

## Organisation

- `crates/openamp-dsp` : le moteur, sans carte son ni interface. Il pourra servir
  plus tard pour un plugin.
- `crates/openamp-audio` : la liaison ASIO et WASAPI, avec cpal.
- `crates/openamp-app` : l'interface (egui), les réglages et les presets.

Vérifications :

```powershell
cargo test --release -p openamp-dsp -p openamp-audio -- --test-threads=1
```

```powershell
cargo run --release -p openamp-audio --example stability -- 20 64
```

Avec `mic` à la fin, le même test envoie aussi le son au premier câble virtuel.
`--example mic_loop` envoie un la 440 dans le câble et le réenregistre à l'autre bout.

## Licence

GPL v3 (voir `LICENSE`). Les exe de la release contiennent le SDK ASIO de
Steinberg, utilisé sous sa licence GPL v3. ASIO est une marque de Steinberg Media
Technologies GmbH. Songsterr est une marque de ses propriétaires. Les noms de groupes cités servent à décrire un style de son :
ce sont des marques de leurs propriétaires.
