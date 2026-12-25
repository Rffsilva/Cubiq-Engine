`animals.bin` holds 37 animal bodies, packed by `tools/pack.py`. All come
from models released under CC0 1.0 (public domain dedication,
https://creativecommons.org/publicdomain/zero/1.0/). The licence was read
from each model's own metadata: for OpenGameArt the entry's licence list
(copy in the data set `nyuuzyou/OpenGameArt-CC0` on Hugging Face), for
Sketchfab the `license` field of the model (`cc0`, copy in Objaverse).

| base | made from | author | source |
|---|---|---|---|
| tiger, lion, bulldog (body) | Tiger | Micket | https://opengameart.org/content/tiger |
| tiger, lion (face, mane) | Löwe, a scanned lion statue | noe-3d.at | https://sketchfab.com/3d-models/4522a4cdc1c14190bf1a8811fa27da32 |
| bulldog (head) | Pug (one of a pair), a scanned figure | The Hunt Museum | https://sketchfab.com/3d-models/0d73ddbb6fa44515b7e64e5e899ee370 |
| hound (body) | Dog Low Poly (rigged) | crownjoshua | https://opengameart.org/content/dog-low-poly-rigged |
| shepherd | 3d wolf | NewDLC | https://opengameart.org/content/3d-wolf |
| cat (body) | Animated Animales Low Poly, the cat | Quaternius | https://opengameart.org/content/animated-animales-low-poly |
| pig | Low Poly Pig | xTerryx | https://opengameart.org/content/low-poly-pig-0 |
| frog | Rana Chilena, a scanned figure | Museo Nacional de Historia Natural de Chile | https://sketchfab.com/3d-models/2d002f73737144f78ec3b3a9161b79d4 |
| crab (one half, mirrored) | Carcinus maenas, a scanned shore crab | darwinmuseum.ru | https://sketchfab.com/3d-models/36fcdd98f9df46fb80750a8faeb5ea3d |
| owl (one half, mirrored; its face and legs are new) | Barn owl, a scanned specimen | Virtual Museums of Małopolska | https://sketchfab.com/3d-models/0e65de5934db4f0eae02835ba7227dcc |
| wolf | Wolf | Micket | https://opengameart.org/content/wolf-1 |
| horse, cow | Realtime Rancher's 3D Model Pack | Lyndon Daniels | https://opengameart.org/content/realtime-ranchers-3d-model-pack |
| doe | Deer Female | CDmir | https://opengameart.org/content/deer-female |
| stag | Old Deer Male | CDmir | https://opengameart.org/content/old-deer-male |
| oryx | Beisa Oryx | Micket | https://opengameart.org/content/beisa-oryx-a-type-of-antelope |
| camel | Camel basemesh | noway | https://opengameart.org/content/camel-basemesh |
| bear | White Bear (low poly) | STKRudy85 | https://opengameart.org/content/white-bear-low-poly |
| boar | Boar | Teh_Bucket | https://opengameart.org/content/boar |
| rhino | White Rhinoceros | Micket | https://opengameart.org/content/white-rhinoceros |
| rabbit | Rabbit | CDmir | https://opengameart.org/content/rabbit-0 |
| mouse | Mouse basemesh | noway | https://opengameart.org/content/mouse-basemesh |
| croc | Crocodile | Micket | https://opengameart.org/content/crocodile |
| lizard | Crocodile | br-n518 | https://opengameart.org/content/crocodile-0 |
| turtle, softshell (its neck and head are new) | Turtle (low poly) | STKRudy85 | https://opengameart.org/content/turtle-low-poly |
| pigeon | Dove Roman white, a scanned specimen, straightened | darwinmuseum.ru | https://sketchfab.com/3d-models/cc36e7c5445a4270b301f7ef938e671a |
| raven | Raven | Teh_Bucket | https://opengameart.org/content/raven-0 |
| rooster | Rooster (animated) | CDmir | https://opengameart.org/content/rooster-animated |
| carp, seaturtle, shark, dolphin, whale, octopus, snake | our own shapes | - | `tools/make` |
| pike | Esox (animated fish) | CDmir | https://opengameart.org/content/esox-animated-fish |

What was done to them: only the shapes were taken, no pictures, rigs or
programs. Low-polygon models were rounded by subdivision, parts were joined
and holes closed (as a distance field, then meshed again), toes were added to
cats, dogs and birds, a bulldog's body was made from the tiger's by changing
its proportions, and every mesh was brought down to 9 to 12 thousand
triangles. The hound's
and the cat's head, ears, tail and paws and the horse's mane, tail and hooves are our own.
`tools/make` holds the programs for the newer ones. Joints were placed by hand and the skin weights worked out from
them. All face +x, stand on 0 and are one unit long from tail to nose.
