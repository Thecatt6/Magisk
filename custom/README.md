# Modifiche personalizzate persistenti (sopravvivono al factory reset)

Questa cartella (`custom/`) è il punto di aggancio per le tue modifiche.
Tutto il suo contenuto viene **incluso nel ramdisk della boot image** durante la
patch del boot (`boot_patch.sh`), quindi risiede nella partizione `boot` /
`vendor_boot` e **non viene cancellato dal ripristino dati di fabbrica** (il
factory reset cancella solo `/data`).

Ad ogni avvio, nella fase `post-fs-data`, il demone Magisk (`magiskd`) esegue
`custom/deploy.sh` come root nel dominio SELinux `magisk` (senza restrizioni).
Lo script ricrea automaticamente in `/data` tutto ciò che ti serve: in questo
modo, anche dopo un factory reset, le modifiche vengono ripristinate al primo
avvio successivo.

## File della cartella

| File / cartella                | Ruolo                                                                                  |
| ------------------------------ | -------------------------------------------------------------------------------------- |
| `VERSION`                      | Versione del payload. Cambiala (es. `1` → `2`) per forzare la riesecuzione di `deploy.sh`. |
| `deploy.sh`                    | Script di deploy eseguito ad ogni avvio (in `post-fs-data`). **Metti qui la tua logica.** |
| `modules-zk/*.zip`             | (opzionale) Zip di moduli Magisk installati con `magisk --install-module` (modo ufficiale, esegue il `customize.sh` del modulo). Esempio: KnoxPatch Enhancer già presente. |
| `modules/<id_modulo>/`         | (opzionale) Moduli Magisk completi da copiare direttamente in `/data/adb/modules` (overlay semplice, attivo nello stesso avvio). |
| `post-fs-data.d/*.sh`          | (opzionale) Script copiati in `/data/adb/post-fs-data.d/` (eseguiti ad ogni boot, presto). |
| `service.d/*.sh`               | (opzionale) Script copiati in `/data/adb/service.d/` (eseguiti più tardi, con `/data` pronto). |
| `files/` o qualsiasi altra dir | (opzionale) File di appoggio: sono disponibili in `$CUSTOMDIR` durante il deploy.     |

### Modifiche già preconfigurate

- **ADB sempre attivo e non autenticato**: `post-fs-data.d/10-adb-unauth.sh`
  (`ro.adb.secure=0`, `persist.sys.usb.config=mtp,adb`) e
  `service.d/10-adb-always-on.sh` (`settings put global adb_enabled 1`,
  riavvio di `adbd`). Niente più prompt "Consenti debug USB?".
- **KnoxPatch Enhancer**: lo zip è in `modules-zk/` e viene installato al
  primo deploy (attivo dal riavvio successivo). L'app KnoxPatch LSPosed è
  separata e richiede LSPosed/Zygisk.

> Nota: `README.md` non viene incluso nel ramdisk (è escluso in fase di patch per
> non sprecare spazio).

## Come aggiungere la tua modifica

1. **Moduli Magisk (consigliato per modifiche a `/system`)**: prendi un modulo
   che installeresti normalmente con Magisk, scompattalo e copia la sua cartella
   in `custom/modules/<id_modulo>/` (deve contenere `module.prop`). Verrà
   reinstallato e montato automaticamente, anche dopo factory reset.

2. **Script di boot**: metti uno script eseguibile in `custom/post-fs-data.d/`
   (fase iniziale, ideale per `resetprop`, mount, permessi) oppure in
   `custom/service.d/` (fase tardiva, ideale per comandi che richiedono il
   sistema completamente avviato).

3. **Logica custom**: modifica direttamente `custom/deploy.sh`: dentro trovi
   gli esempi già pronti (`resetprop`, copia file, ecc.) e la variabile
   `$CUSTOMDIR` che punta alla cartella con i tuoi file nel ramdisk.

4. Aggiorna il numero in `custom/VERSION` ogni volta che cambi i contenuti
   (altrimenti, sui dispositivi non resettati, `deploy.sh` non viene ri-eseguito).

## Build e installazione

```sh
# Build completa (binari nativi + APK Magisk con il payload integrato)
./build.py all

# Oppure, dopo aver modificato solo la cartella custom/, rigenera l'app:
./build.py app
```

Installa l'APK risultante e usa **"Installa → Installazione diretta"** (Direct
Install), oppure flasha il pacchetto da recovery: il patcher incorporerà
automaticamente la cartella `custom/` nel ramdisk.

## Come funziona (dettagli tecnici)

- `scripts/boot_patch.sh`: dopo aver aggiunto i file standard di Magisk
  (`magisk.xz`, `stub.xz`, `init-ld.xz`) in `overlay.d/sbin/`, se trova una
  cartella `custom/` accanto allo script, la aggiunge nel ramdisk in
  `overlay.d/sbin/custom/...` (cartelle e permessi vengono preservati).
- `magiskinit`: in fase di avvio sposta i contenuti di `overlay.d/sbin/` nella
  tmpfs di Magisk (`/sbin` o `/debug_ramdisk`), quindi `custom/` risulta
  accessibile a `magiskd`.
- `native/src/core/bootstages.rs`: durante `post-fs-data`, `magiskd` confronta
  `custom/VERSION` con il marcatore `/data/adb/.custom_version`. Se differisce
  (o il marcatore manca, come dopo un factory reset), esegue `custom/deploy.sh`
  e aggiorna il marcatore.

## Aggiornare la ROM / Magisk

Quando aggiorni Magisk, ripeti la patch del boot (o il Direct Install) con il
tuo APK personalizzato: la cartella `custom/` viene reinserita nel nuovo
ramdisk. Dopo un factory reset il meccanismo si riattiva da solo.
