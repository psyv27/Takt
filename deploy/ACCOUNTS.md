# Takt Accounts — закрытый пилот на Ubuntu 24.04 LTS

Accounts API развёртывается отдельно от `takt-relay` (порт TCP 7443). Этот документ —
план действий для оператора, а не подтверждение, что сервис уже установлен.
Ничего на действующем relay менять не требуется. Внешний порт или новая платная VM
для закрытого пилота не нужны.

## Границы пилота

- По умолчанию и в поставляемой службе systemd `server.mjs serve` слушает только
  `127.0.0.1:8443`. Сервис принимает HTTPS origin `https://127.0.0.1:8443`.
  Для тестов Android на отдельном ПК доступны USB и явная привязка к одному
  частному IPv4 через `TAKT_ACCOUNTS_LAN_IPV4` по [инструкции Android](ANDROID.md).
  Для службы на VM оставьте эту переменную незаданной. Не открывать 8443 в OCI, UFW или
  iptables. Не пробрасывать его на публичный интерфейс, не менять доступ по SSH.
- Доступ с другого ПК возможен через **локальный SSH-туннель** с разрешённой учётной
  записью администратора, а не через общедоступный адрес. Это закрытая проверка, а не
  схема подключения конечных пользователей: не выдавать друзьям ключ SSH к VM.
- Участники сообществ могут обмениваться текстом через Accounts. TLS 1.3 защищает
  передачу, а **сервер и держатели резервных копий могут читать сообщения в SQLite**.
  Для этого чата сквозного шифрования нет. API разрешает доступ к переписке только
  действующим участникам, включая владельца Takt на общих основаниях. В личных
  комнатах TKR2 изменений нет. Голосовые каналы сообществ пока доступны в каталоге.
- Клиент получает до 50 последних сообщений. В БД остаётся до 500 на канал и до
  10 000 на весь сервис. При достижении общего лимита старые сообщения могут
  исчезнуть раньше, чем канал превысит свой лимит. Для защиты от повторной отправки
  остаётся до 10 000 дополнительных квитанций удалённых сообщений без их текста.
- Для выхода в интернет необходим отдельный проект публичного доступа: доверенное
  TLS-имя, явная конфигурация origin/адреса, ограничения запросов и доверенных прокси,
  мониторинг ресурсов, проверка обновлений и интеграции клиента. Не подменять
  loopback-порт публичным прокси, сохранив ложный `Host/Origin`.

## 1. Подготовка и установка

Перед установкой проверить свободную память и место, а также состояние relay:

```sh
free -h
df -h / /var
sudo systemctl is-active takt-relay.service
sudo ss -ltnp
```

На VM с 1 ГБ RAM держать один процесс Accounts. Приложение ограничивает одновременно
выполняемые Argon2id-запросы; systemd unit добавляет `MemoryHigh=256M`, `MemoryMax=320M`,
лимит 96 МБ старого поколения V8 и максимум 64 задачи. Это первоначальные настройки,
не результат нагрузочного тестирования на VM. Сначала измерить их на закрытом пилоте.

Нужен Node.js LTS 24.x, **не ниже 24.15.0** (в том числе `node:sqlite` и
`node:crypto` Argon2id). Использовать актуальный проверенный исправленный релиз
из официального дистрибутива Node.js, с проверкой подписи манифеста выпуска и
SHA-256 архива против этого манифеста. Не исполнять скачанный `curl | sh`.
Установить проверенные файлы Node в `/opt/takt-accounts/node/` (владелец root, без
права записи сервисом). Групповой голос использует библиотеку `ws`, закреплённую
в `accounts/package-lock.json`. Сборка устанавливает её проверенные файлы из lockfile;
на сервере `npm install` не требуется. Не подключать публичный сервер до проверки
стендовой сборки с несколькими клиентами. Для резервных копий нужен CLI `sqlite3`.

```sh
/opt/takt-accounts/node/bin/node --version
/opt/takt-accounts/node/bin/node --input-type=module -e 'import {argon2} from "node:crypto"; import {DatabaseSync} from "node:sqlite"; console.log(typeof argon2, typeof DatabaseSync)'
```

Оба значения должны быть `function`. На машине сборки протестировать ровно тот
кандидат, который будет отправлен (из корня репозитория):

```sh
npm ci --prefix accounts --ignore-scripts --omit=optional
npm audit --prefix accounts --omit=dev --audit-level=moderate
node --test accounts/*.test.mjs integration/*.test.mjs
node --check accounts/public/app.js
node --check accounts/public/sw.js
```

Зафиксировать проверенный идентификатор выпуска. Для архива использовать явный
список файлов, **не** архивировать `accounts/` целиком (там могут быть секреты и
локальные БД). Выполнять на машине сборки с GNU tar:

```sh
release=accounts-pilot-001 # заменить уникальным идентификатором проверенной сборки
tar -czf "$release.tar.gz" -C accounts \
  server.mjs service.mjs identity.mjs communities.mjs messages.mjs social.mjs voice.mjs media.mjs package.json package-lock.json \
  node_modules/ws/browser.js node_modules/ws/index.js node_modules/ws/LICENSE \
  node_modules/ws/package.json node_modules/ws/README.md node_modules/ws/wrapper.mjs \
  node_modules/ws/lib/buffer-util.js node_modules/ws/lib/constants.js node_modules/ws/lib/event-target.js \
  node_modules/ws/lib/extension.js node_modules/ws/lib/limiter.js node_modules/ws/lib/permessage-deflate.js \
  node_modules/ws/lib/receiver.js node_modules/ws/lib/sender.js node_modules/ws/lib/stream.js \
  node_modules/ws/lib/subprotocol.js node_modules/ws/lib/validation.js node_modules/ws/lib/websocket-server.js \
  node_modules/ws/lib/websocket.js \
  public/index.html public/style.css public/app.js public/manifest.webmanifest \
  public/sw.js public/media-web.js public/voice-web.js public/voice-worklet.js public/takt-192.png public/takt-512.png
sha256sum "$release.tar.gz"
```

Передать оператору архив и его контрольную сумму по доверенному каналу; отдельно
два файла из `deploy/` — `takt-accounts.service`, `backup-accounts.sh`. На VM проверить
SHA-256 и список архива (`tar -tzf`): ровно указанные выше файлы, без абсолютных путей,
`..` или ссылок. Распаковать от непривилегированного пользователя в новый приватный
каталог, не в `/opt` и не поверх действующего сервиса.

Пример установки проверенного распакованного выпуска, выполняемый **только
оператором**. `stage` — его личный временный каталог распаковки, `release` — тот же
идентификатор. Не повторять начальную установку поверх существующей БД.

```sh
(
set -eu
getent passwd takt-accounts >/dev/null || sudo useradd --system --user-group \
  --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin takt-accounts
sudo install -d -m 0755 /opt/takt-accounts/releases
sudo install -d -o root -g takt-accounts -m 0750 /etc/takt-accounts
sudo install -d -o takt-accounts -g takt-accounts -m 0700 /var/lib/takt-accounts

stage="$HOME/accounts-pilot-stage" # указать фактический распакованный каталог
release=accounts-pilot-001
dest="/opt/takt-accounts/releases/$release"
sudo mkdir -m 0755 "$dest" # новый, не существующий каталог
sudo install -d -m 0755 "$dest/public" "$dest/node_modules/ws/lib"
sudo install -o root -g root -m 0644 "$stage"/{server,service,identity,communities,messages,voice,media}.mjs "$stage"/{package.json,package-lock.json} "$dest/"
sudo install -o root -g root -m 0644 "$stage/node_modules/ws/"{browser.js,index.js,LICENSE,package.json,README.md,wrapper.mjs} "$dest/node_modules/ws/"
sudo install -o root -g root -m 0644 "$stage/node_modules/ws/lib/"{buffer-util.js,constants.js,event-target.js,extension.js,limiter.js,permessage-deflate.js,receiver.js,sender.js,stream.js,subprotocol.js,validation.js,websocket-server.js,websocket.js} "$dest/node_modules/ws/lib/"
sudo install -o root -g root -m 0644 "$stage/public/"{index.html,style.css,app.js,manifest.webmanifest,sw.js,media-web.js,voice-web.js,voice-worklet.js,takt-192.png,takt-512.png} "$dest/public/"
sudo ln -s "$dest" /opt/takt-accounts/current # только первая установка
)
```

Команды с `{...}` рассчитаны на Bash (обычная оболочка Ubuntu). Код и Node
должны быть доступны для чтения, но недоступны для изменения `takt-accounts`.

## 2. TLS для закрытого пилота

Для `https://127.0.0.1:8443` требуется сертификат сервера с `subjectAltName=IP:127.0.0.1`,
подписанный специально созданным CA пилота. Не использовать соседний ключ relay,
не выключать TLS-проверку и не использовать браузерное исключение.

На доверенном компьютере оператора с OpenSSL в **новом закрытом каталоге вне Git**
создать временный CA. Пароль шифрования ключа CA вводится интерактивно и остаётся
у оператора. Ключ CA никогда не копируется на VM:

```sh
umask 077
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 -aes-256-cbc -out pilot-ca.key
openssl req -new -x509 -key pilot-ca.key -sha256 -days 90 \
  -subj '/CN=Takt staging CA' \
  -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
  -addext 'keyUsage=critical,keyCertSign,cRLSign' -out pilot-ca.crt
```

На VM (сначала проверить, что ключа ещё нет) создать отдельный ключ сервера и CSR:

```sh
(
set -eu
# noclobber не даёт перезаписать уже существующий ключ, umask ограничивает доступ сразу.
sudo sh -c 'umask 077; set -C; openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:3072 > /etc/takt-accounts/tls.key'
sudo chown root:takt-accounts /etc/takt-accounts/tls.key
sudo chmod 0640 /etc/takt-accounts/tls.key
sudo openssl req -new -key /etc/takt-accounts/tls.key -subj '/CN=127.0.0.1' -out /etc/takt-accounts/pilot.csr
)
```

Получить только CSR по доверенному SSH, сверить его источник, подписать на
доверенном ПК оператора. Создать текстовый файл `pilot-leaf.ext`:

```ini
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=serverAuth
subjectAltName=IP:127.0.0.1
```

```sh
openssl x509 -req -in pilot.csr -CA pilot-ca.crt -CAkey pilot-ca.key -CAcreateserial \
  -out tls.crt -days 30 -sha256 -extfile pilot-leaf.ext
openssl verify -CAfile pilot-ca.crt -purpose sslserver -verify_ip 127.0.0.1 tls.crt
openssl x509 -in pilot-ca.crt -noout -fingerprint -sha256
```

Передать `tls.crt` на VM; установить `sudo install -m 0644 -o root -g root tls.crt
/etc/takt-accounts/tls.crt`. Не передавать `pilot-ca.key`. Клиентам для проверки
передаётся только публичный `pilot-ca.crt`, с независимой сверкой отпечатка SHA-256.
Истечение сертификата контролируется оператором; обновлять до срока и перезапускать
только Accounts, с повторной проверкой TLS. После пилота удалить доверие к CA клиента.

## 3. Создать владельца и запустить сервис

Установка unit сама по себе не создаёт владельца. Выполняется один раз в реальном
терминале; если уже есть владелец, команда отказывается его заменять. Ввести
выбранное оператором имя (3-32 латинских буквы/цифры/`_`) и собственный уникальный
пароль (15-128 символов). **Никогда** не передавать его аргументом, через переменную
окружения, в скрипте или в чате. Пример с именем-плейсхолдером:

```sh
sudo -u takt-accounts env TAKT_ACCOUNTS_DB=/var/lib/takt-accounts/accounts.sqlite \
  /opt/takt-accounts/node/bin/node /opt/takt-accounts/current/server.mjs init-owner YOUR_USERNAME
```

Установить unit и helper из переданного проверенного `deploy/`:

```sh
sudo install -m 0644 takt-accounts.service /etc/systemd/system/takt-accounts.service
sudo install -m 0755 backup-accounts.sh /usr/local/sbin/takt-accounts-backup
sudo systemd-analyze verify /etc/systemd/system/takt-accounts.service
sudo systemctl daemon-reload
sudo systemctl start takt-accounts.service
sudo systemctl is-active takt-accounts.service
sudo journalctl -u takt-accounts.service -n 30 --no-pager
sudo ss -ltnp | grep ':8443'
sudo systemctl is-active takt-relay.service
```

Проверить, что 8443 слушает **только `127.0.0.1`**, а relay остался активен. Unit
ограничивает доступ к ФС, устройствам, сети (только loopback) и capabilities. Не
включать `MemoryDenyWriteExecute` без проверки: V8 использует JIT. Не снимать
ограничения при ошибке запуска без анализа журнала. После успешной ручной проверки
включить автозапуск: `sudo systemctl enable takt-accounts.service`.

## 4. Проверка из Windows через SSH

С разрешённого IP, используя уже имеющийся SSH-доступ оператора (ключ остаётся у
оператора), создать локальный туннель, подставив свой действующий SSH-адрес/алиас:

```powershell
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8443:127.0.0.1:8443 ubuntu@YOUR_SERVER
```

Не выбирать другой локальный порт: текущий сервер строго проверяет origin.
Не отключать проверку SSH host key. Не передавать приватный SSH-ключ пользователям.
Во втором окне проверить с доверенным публичным сертификатом CA:

```powershell
curl.exe --cacert .\pilot-ca.crt --fail https://127.0.0.1:8443/
curl.exe --cacert .\pilot-ca.crt -i https://127.0.0.1:8443/api/me
```

Ожидается HTTP 200 для страницы, 401 для `/api/me` без сеанса; HTTP-клиент без
доверия к CA должен отказать TLS-подключению. Браузер и клиент Windows должны
использовать то же проверенное имя/IP. Нативный клиент использует WinHTTP/Schannel
и обязательный TLS 1.3; начальный пилот ориентирован на Windows 11, работа этого
API на Windows 10 пока не подтверждена. Не понижать TLS до 1.2 для совместимости.
Для системного доверия импортировать CA в `CurrentUser\Root` только на отдельном
тестовом аккаунте Windows после сверки отпечатка, записать его Thumbprint и удалить
этот сертификат из хранилища по завершении. Не создавать доверие глобально на чужих ПК.

Пример (Windows PowerShell, на тестовом аккаунте): сначала вывести SHA-256 сертификата
из DER и сверить его с известным отпечатком, полученным отдельно от файла CA:

```powershell
$file = (Resolve-Path .\pilot-ca.crt).Path
$cert = [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($file)
$sha = [System.Security.Cryptography.SHA256]::Create()
[BitConverter]::ToString($sha.ComputeHash($cert.RawData)).Replace('-', ':')
$sha.Dispose()
```

Только после успешной сверки:

```powershell
$existing = "Cert:\CurrentUser\Root\$($cert.Thumbprint)"
if (Test-Path -LiteralPath $existing) { throw 'CA уже установлен; не изменяйте существующее доверие.' }
$imported = Import-Certificate -FilePath $file -CertStoreLocation Cert:\CurrentUser\Root
$imported.Thumbprint # сохранить точное значение для удаления по завершении пилота
```

После пилота удалить именно этот импортированный CA, сначала прочитав его по
сохранённому идентификатору и сверив название и отпечаток:

```powershell
$thumbprint = $imported.Thumbprint # или точное ранее сохранённое значение
if ($thumbprint -notmatch '^[0-9A-Fa-f]{40}$') { throw 'Не указан полный Thumbprint' }
$path = "Cert:\CurrentUser\Root\$thumbprint"
Get-Item -LiteralPath $path
# После сверки — удалить только этот сертификат:
Remove-Item -LiteralPath $path -Confirm
```

Проверить вход созданного владельца, регистрацию тестового аккаунта,
создание сообщества и каналов, одноразовый код и отказ при его повторном использовании.
Обменяться сообщениями, исключить участника и проверить отказ при чтении и отправке.
Проверить блокировку и отзыв сеансов. Для разных пользователей
использовать разные профили браузера. После завершения теста выполнить выход,
удалить тестовое доверие, закрыть SSH-туннель.

Через туннель все запросы имеют loopback-адрес для серверного IP-лимита; серия
регистраций/входов нескольких тестовых клиентов может достичь общего лимита.
Не отключать защиту для теста: дождаться истечения окна и повторить.
Все сеансы одного аккаунта разделяют три минутных лимита. При превышении API
возвращает HTTP 429 и `Retry-After: 60`. Попытка отправки сообщения расходует
одновременно лимит отправок и общий лимит изменений.

| Операция | Лимит в минуту | Код отказа |
| --- | ---: | --- |
| Изменение данных через `/api/action` | 120 | `action_limited` |
| Отправка текста | 30 | `message_limited` |
| Чтение истории | 180 | `history_limited` |

IP-лимиты используют
адрес сокета (`req.socket.remoteAddress`), а не произвольный `X-Forwarded-For`.
Если позже появится обратный прокси, его IP-лимиты будут общими, пока не будет
спроектирована отдельная схема доверия к прокси и ограничений запросов.

## 5. Резервные копии, обновление и откат

`sudo /usr/local/sbin/takt-accounts-backup` делает online SQLite backup через штатную
операцию `.backup`, проверяет `application_id`, целостность и foreign keys. Результат
с уникальным именем сохраняется в `/var/backups/takt-accounts` (root 0700, файл 0600).
База **конфиденциальна**. Она содержит хеши паролей, сеансов и приглашений,
метаданные и читаемый текст переписки. Очистка истории в рабочей базе не
удаляет старые сообщения из предыдущих снимков.
Не отправлять архив в Git, чат, публичную папку или незашифрованное облако.
Оператор должен организовать шифрованную отдельную копию, проверять восстановление
на отдельной staging-базе, свободное место и срок хранения. Скрипт намеренно не
удаляет старые копии и не включает автоматическое расписание.

### Переход со схемы v1 на v2

1. Проверить архив, сохранить путь прежнего выпуска командой
   `readlink -f /opt/takt-accounts/current` и установить новый выпуск в отдельный
   каталог. Остановить только Accounts. Сделать и проверить снимок базы v1 до
   первого запуска любого нового кода, который открывает эту базу. Проверить
   `PRAGMA user_version;` в режиме `sqlite3 -readonly` и записать версию снимка.
2. Переключить символьную ссылку на новый выпуск атомарно через `mv -Tf` в том
   же каталоге и запустить Accounts. При первом открытии SQLite код v2 добавляет
   таблицы `message_receipts` и `channel_messages` и меняет `user_version` на 2
   в одной транзакции. Аккаунты, сеансы, сообщества и приглашения сохраняются.
   Обновление базы может завершиться даже при последующей ошибке запуска HTTPS.
3. Проверить фактическую версию схемы, целостность, внешние ключи и сценарии
   раздела 4. Для новой установки создаётся сразу схема v2.

Если новый код не работает и схема базы **не изменилась**, остановить Accounts,
вернуть ссылку на проверенный старый выпуск и запустить. Код v1 отклонит базу v2.
Для возврата к v1 после миграции восстановить **снимок v1 до обновления** вместе с
соответствующим выпуском. Не менять `user_version` вручную. Согласовать потерю
новых данных, в том числе переписки после снимка, до восстановления. Сохранить
копию v2 отдельно под ограниченным доступом. Не копировать SQLite поверх открытой
базы, включая её `-wal`, `-shm` и `-journal`.

При восстановлении (отдельное осознанное действие оператора) остановить Accounts,
убедиться, что процесс полностью завершён, сохранить всю прежнюю директорию данных
в защищённый карантин и подготовить новую StateDirectory 0700. Установить заранее
проверенную резервную копию как `accounts.sqlite` с владельцем `takt-accounts` и
правами 0600. Не смешивать журнал/sidecar-файлы разных копий. До запуска отдельно
проверить `PRAGMA application_id;` (1413565268) и `PRAGMA user_version;`
(1 для восстановления v1 или 2 для восстановления v2). При несовпадении остановиться.
Для обоих вариантов отозвать восстановленные сеансы и приглашения до запуска,
чтобы старые коды и токены оставались недействительными.

```sql
BEGIN IMMEDIATE;
DELETE FROM sessions;
DELETE FROM community_invites;
UPDATE users SET generation = generation + 1;
COMMIT;
PRAGMA integrity_check;
PRAGMA foreign_key_check;
```

Выполнять SQL как `takt-accounts` в sqlite3, только на восстановленной копии. Также
сверить и восстановить блокировки, роли, удаления и другие изменения безопасности,
произошедшие после точки восстановления. Откат базы теряет более свежие данные:
не автоматизировать его при обычной ошибке старта. Зафиксировать действие оператора
отдельно; резервная копия также возвращает журнал действий к старому состоянию.

## 6. Что ещё нужно доказать до реального сервера

- Запуск и реальные директивы systemd на Ubuntu (`systemd-analyze verify`, журнал,
  `systemctl show ... -p MemoryPeak -p MemoryCurrent`, перезапуск и восстановление).
- Проверка расхода ресурсов при двух одновременно выполняемых хешированиях,
  совместной работе Accounts и relay, при большом списке сообществ и пользователей.
- Проверка скрипта резервного копирования и полного восстановления на тестовой VM
  до использования с настоящей БД. Сертификат и ключи — отдельный защищённый процесс.
- Проверка клиентских подключений из двух разных сетей с полноценной публичной
  TLS-конфигурацией; SSH-туннель этого не доказывает.
