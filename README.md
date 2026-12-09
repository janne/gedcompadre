# Gedcompadre

En svensk släktutforskare för macOS, Windows och Linux. Appen läser GEDCOM-filer lokalt. Sök på namn, årtal eller person-ID för att centrera personen i trädet. Trädet visar fokuspersonens partner och syskon samt alla registrerade släktled av anor och ättlingar. Menyn **Syskon** bestämmer hur långt ut i sidogrenarna trädet visar släktingar. Välj exempelvis **Sysslingar** för att även se kusiner, sysslingar och personerna som förbinder dem med fokuspersonen. Klicka på ett barn för att följa dess gren. Syskonen behåller sin inbördes ordning. **Anpassa zoom** anpassar zoomen till de synliga släktingarna. Sökningen omfattar hela arkivet. Dra bakgrunden för att panorera och zooma med rullhjulet, en nypgest eller knapparna. Personkortet i sidopanelen visar livshändelser och länkar till syskon. Bakåt och Framåt följer din besökshistorik. Cmd+F på Mac och Ctrl+F på Windows och Linux fokuserar sökfältet.

## Kör på Mac

Med [Mise](https://mise.jdx.dev/) installerat, kör från projektmappen:

```sh
mise install rust@stable
mise exec rust@stable -- cargo run --locked
```

Om länkaren saknas kan du installera Apples kommandoradsverktyg med `xcode-select --install`.

## Kör på Windows

Installera stabil Rust med [rustup](https://rustup.rs/) och Visual Studio Build Tools med arbetsbelastningen för skrivbordsutveckling i C++. Kör sedan `cargo run --locked` i projektmappen.

## Kör på Linux

Packa upp `Gedcompadre-Linux-x64.zip` och kör `./Gedcompadre` från den uppackade mappen. Versionen är byggd för x86-64 med Debian 12 som bas och stöder X11 och Wayland. För WAV-uppspelning används `aplay` (paketet `alsa-utils` på Debian).

## Välj fil

Appen kommer ihåg den senast öppnade filens sökväg för ditt användarkonto och öppnar filen igen vid nästa start. Om filen har flyttats får du välja den igen. Utan en sparad sökväg söker appen rekursivt i arbetskatalogens `data/` och öppnar den största läsbara GEDCOM-filen med personposter. Vid första start kan du välja **Öppna Disgen-mapp…** och peka ut en uppackad Disgen-mapp. Appen söker även i undermappar och öppnar den största läsbara .ged-filen med personposter. Du kan också använda **Öppna GEDCOM…** eller ange en sökväg som argument, exempelvis `cargo run --locked -- "mitt arkiv.ged"`. Läsaren stöder UTF-8 och förstår familjelänkar i både personposter och familjeposter. Namn, platser och fritext visas som de står i källan.

## Bygg en körbar fil

Kör `cargo build --release --locked` på önskad plattform. Resultatet blir `target/release/gedcompadre` på Mac och Linux och `target/release/gedcompadre.exe` på Windows. Om Rust hanteras av Mise kan du sätta `mise exec rust@stable --` före Cargo-kommandona.

## Bilder och ljud i Disgen

Öppna den uppackade Disgen-mappen med **Öppna Disgen-mapp…**. Om GEDCOM-filen ligger i samma mappstruktur som `Data/disgen.db` och `DgPic`, kan personkortet visa lokala JPEG- och PNG-bilder samt spela WAV-filer. Kopplingen bygger på databasens person-ID och en namnkontroll mot GEDCOM-exporten. Klicka på en bild för att förstora den.

Disgen-mappen behandlas som skrivskyddad. Appen öppnar databasen med SQLite-inställningarna `mode=ro` och `immutable=1`. Appens egna inställningar sparas separat i användarprofilen.

## Tidslinje och källor

Personkortet läser personens och parrelationernas notiser från den skrivskyddade Disgen-databasen. Tidslinjen visar bland annat bostadsorter, yrken, flyttar och giftermål. Notiser med ett känt datum sorteras kronologiskt. Under **Textnotiser** kan du öppna längre texter. Klicka på **Källhänvisningar** under en händelse eller text för att läsa dess källuppgifter. En fristående GEDCOM-fil visar de livshändelser som finns i exporten.
