# Modifiche personalizzate persistenti (sopravvivono al factory reset)

## Il problema

I **moduli Magisk** vivono in `/data/adb/modules` e gli script in
`/data/adb/post-fs-data.d` / `/data/adb/service.d`: risiedono tutti nella
partizione **`/data`**, che il *ripristino dati di fabbrica* (factory reset)
cancella completamente. Per questo un modulo, per quanto ben fatto, non
sopravvive al reset.

## La soluzione: payload nel ramdisk della boot image

Il **ramdisk** della boot image (o di `vendor_boot`/`init_boot`) **non viene
toccato dal factory reset**. Magisk stesso usa questo spazio per i suoi
binari (`magisk.xz`, `stub.xz`, `init-ld.xz` in `overlay.d/sbin/`).

Questo fork aggiunge un meccanismo generico per **cuocere le tue modifiche
dentro il ramdisk** e farle ri-applicare automaticamente ad ogni avvio:

```
custom/                         ← cartella nel repository (i TUOI file)
├── VERSION                     ← versione del payload (bumpala per ri-deployare)
├── deploy.sh                   ← script eseguito da magiskd ad ogni avvio
├── modules/<id_modulo>/        ← moduli Magisk reinstallati in automatico
├── post-fs-data.d/*.sh         ← script boot (fase iniziale) reinstallati
└── service.d/*.sh              ← script boot (fase tardiva) reinstallati
```

Flusso completo:

1. **Al patch del boot** (`scripts/boot_patch.sh`): l'intera cartella `custom/`
   viene aggiunta nel ramdisk in `overlay.d/sbin/custom/...`.
2. **All'avvio**, `magiskinit` sposta i contenuti di `overlay.d/sbin/` nella
   tmpfs di Magisk (`/sbin` o `/debug_ramdisk`): la cartella `custom/` risulta
   quindi sempre disponibile, *anche senza `/data`*.
3. **In `post-fs-data`**, il demone (`native/src/core/bootstages.rs`)
   confronta `custom/VERSION` con il marcatore `/data/adb/.custom_version`:
   - se il marcatore **manca** (factory reset, primo avvio) o la versione è
     **diversa** (hai aggiornato il payload), esegue `custom/deploy.sh` come
     root nel dominio SELinux `magisk` (senza restrizioni) e aggiorna il
     marcatore;
   - altrimenti non fa nulla (avvio normale, costo zero).
4. `deploy.sh` ricrea in `/data` moduli, script e qualsiasi altra modifica:
   dopo un factory reset tutto torna come prima **al primo riavvio**, senza
   intervento manuale.

I moduli installati da `deploy.sh` finiscono in `/data/adb/modules` *prima*
che Magisk monti i moduli, quindi vengono attivati **già nello stesso avvio**
(nessun secondo riavvio necessario).

## Come usarlo

### 1. Prepara il payload nella cartella `custom/`

- **Moduli** (il modo più pulito per aggiungere/sostituire file di sistema):
  copia la cartella di un modulo (con il suo `module.prop`) in
  `custom/modules/<id_modulo>/`.
- **Script di boot**: metti script eseguibili in `custom/post-fs-data.d/`
  (presto, ideale per `resetprop`, permessi, mount) o in `custom/service.d/`
  (tardi, con sistema completamente avviato).
- **Logica tua**: modifica `custom/deploy.sh` (ha esempi commentati e la
  variabile `$CUSTOMDIR` che punta alla cartella dei tuoi file nel ramdisk).

### 2. Bumpa la versione

Incrementa il numero in `custom/VERSION` ogni volta che cambi i contenuti:
sui dispositivi già configurati è così che forzi la ri-esecuzione di
`deploy.sh`. (Dopo un factory reset riparte da solo.)

### 3. Compila e installa

```sh
./build.py all
```

Installa l'APK risultante e usa **Installa → Installazione diretta**
(oppure flasha lo zip da recovery). La cartella `custom/` viene inclusa nel
ramdisk automaticamente.

### Dopo un factory reset

Niente da fare: al primo avvio Magisk trova il marcatore `.custom_version`
mancante, esegue `deploy.sh` e rimette tutto a posto (moduli e script).
L'unica cosa che devi reinstallare è l'**APK di Magisk** come app (serve solo
per l'interfaccia grafica: il demone e le tue modifiche funzionano anche
senza, perché vivono nel ramdisk; lo stub in ramdisk peraltro reinstalla
automaticamente l'app manager quando trova rete/Play Store).

## Modifiche preconfigurate in questo fork

### 1. ADB sempre attivo e non autenticato

Due script di boot (reinstallati a ogni deploy in `/data/adb/...d/`) tengono
il debug USB sempre acceso **senza** la finestra "Consenti debug USB?":

- `custom/post-fs-data.d/10-adb-unauth.sh` (presto, prima di `adbd`):
  - `ro.adb.secure=0` → niente autorizzazione RSA (ADB non autenticato);
  - `persist.sys.usb.config=mtp,adb` e `sys.usb.config=mtp,adb` → ADB nelle
    funzioni USB di default.
- `custom/service.d/10-adb-always-on.sh` (a boot completo):
  - `settings put global adb_enabled 1` → interruttore "Debug USB" forzato su ON
    (anche se non era mai stato abilitato in sviluppo);
  - riavvia `adbd` (`setprop ctl.restart adbd`) per applicare subito.

Risultato: dopo il flash, ADB è raggiungibile da qualsiasi host senza prompt,
e dopo un factory reset si riattiva da solo al primo avvio.

> Nota sicurezza: `ro.adb.secure=0` disabilita il controllo chiavi: chiunque
> abbia accesso fisico USB può avere shell ADB. Usalo consapevolmente.

### 2. KnoxPatch (KnoxPatch Enhancer)

Lo zip ufficiale del modulo **KnoxPatch Enhancer v0.4** (Salvo Giangreco) è
bundlato in `custom/modules-zk/`. Al primo deploy viene installato con il
programma ufficiale Magisk (`magisk --install-module`), quindi vengono eseguiti
tutti i suoi controlli/One UI e le patch.

- Il modulo Enhancer è il flashable Magisk e si attiva dopo **un riavvio**
  (i moduli installati vengono montati da Magisk al boot successivo: dopo un
  factory reset quindi è attivo dal secondo avvio).
- L'**app KnoxPatch** (LSPosed/Xposed, `io.mesalabs.knoxpatch`) è separata e
  richiede **LSPosed/Zygisk** abilitato: non è un modulo Magisk e va installata
  come APK + LSPosed a parte se servono le patch coperte solo da Xposed
  (es. Samsung Health, Secure Folder in certi casi). L'Enhancer copre le
  parti non Xposed (es. Galaxy Wearable).

Per aggiungere altri moduli zip basta copiare il loro `.zip` in
`custom/modules-zk/` e bumpare `custom/VERSION`.

## Note tecniche

- **Spazio nel ramdisk**: è limitato (qualche decina di MB). Tieni il payload
  leggero; `README.md` è escluso automaticamente.
- **Sicurezza**: `deploy.sh` gira come root senza vincoli SELinux. È potente
  quanto un modulo, ma con la persistenza del ramdisk.
- **Aggiornamenti Magisk/ROM**: ripeti la patch del boot con il tuo APK
  personalizzato (Direct Install o flash): la cartella `custom/` viene
  reinserita nel nuovo ramdisk.
- **Percorso runtime**: la cartella è in `$MAGISKTMP/custom`
  (`/sbin/custom` o `/debug_ramdisk/custom`); lo script la riceve anche come
  `$CUSTOMDIR`.
