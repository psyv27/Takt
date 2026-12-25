# Takt Accounts — закрытый пилот на Ubuntu 24.04 LTS

Accounts API развёртывается отдельно от `takt-relay` (порт TCP 7443). Этот документ —
план действий для оператора, а не подтверждение, что сервис уже установлен.
Ничего на действующем relay менять не требуется. Внешний порт или новая платная VM
для закрытого пилота не нужны.

## Границы пилота

- `server.mjs serve` привязывается только к `127.0.0.1:8443`; принимаемый HTTPS origin
  также зафиксирован как `https://127.0.0.1:8443`. Не открывать 8443 в OCI, UFW или
  iptables. Не пробрасывать его на публичный интерфейс, не менять доступ по SSH.
- Доступ с другого ПК возможен через **локальный SSH-туннель** с разрешённой учётной
  записью администратора, а не через общедоступный адрес. Это закрытая проверка, а не
  схема подключения конечных пользователей: не выдавать друзьям ключ SSH к VM.
- Реальные каналы для переписки/голоса через Accounts ещё не связаны с relay; база
  содержит учётные записи, права и метаданные. Не выдавать этот этап за готовый чат.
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
права записи сервисом). Внешних npm-зависимостей у Accounts нет; `npm install` на
сервере не требуется. Для резервных копий нужен системный CLI `sqlite3`.

```sh
/opt/takt-accounts/node/bin/node --version
/opt/takt-accounts/node/bin/node --input-type=module -e 'import {argon2} from "node:crypto"; import {DatabaseSync} from "node:sqlite"; console.log(typeof argon2, typeof DatabaseSync)'
```

Оба значения должны быть `function`. На машине сборки протестировать ровно тот
кандидат, который будет отправлен (из корня репозитория):

```sh
cd accounts
node --test *.test.mjs
node --check public/app.js
cd ..
```

Зафиксировать проверенный идентификатор выпуска. Для архива использовать явный
список файлов, **не** архивировать `accounts/` целиком (там могут быть секреты и
локальные БД). Выполнять на машине сборки с GNU tar:

```sh
release=accounts-pilot-001 # заменить уникальным идентификатором проверенной сборки
tar -czf "$release.tar.gz" -C accounts \
  server.mjs service.mjs identity.mjs communities.mjs package.json \
  public/index.html public/style.css public/app.js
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
sudo install -d -m 0755 "$dest/public"
sudo install -o root -g root -m 0644 "$stage"/{server,service,identity,communities}.mjs "$stage/package.json" "$dest/"
sudo install -o root -g root -m 0644 "$stage/public/"{index.html,style.css,app.js} "$dest/public/"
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

Проверить вход созданного владельца, регистрацию тестового (не личного) аккаунта,
создание сообщества/каналов, одноразовый код и его повторное использование,
исключение пользователя, блокировку и отзыв сеансов. Для разных пользователей
использовать разные профили браузера. После завершения теста выполнить выход,
удалить тестовое доверие, закрыть SSH-туннель.

Через туннель все запросы имеют loopback-адрес для серверного IP-лимита; серия
регистраций/входов нескольких тестовых клиентов может достичь общего лимита.
Не отключать защиту для теста: дождаться истечения окна и повторить.
API ограничивает операции изменения данных на один аккаунт: 120 действий в минуту,
при превышении — HTTP 429 `action_limited` и `Retry-After: 60`. IP-лимиты используют
адрес сокета (`req.socket.remoteAddress`), а не произвольный `X-Forwarded-For`.
Если позже появится обратный прокси, его IP-лимиты будут общими, пока не будет
спроектирована отдельная схема доверия к прокси и ограничений запросов.

## 5. Резервные копии, обновление и откат

`sudo /usr/local/sbin/takt-accounts-backup` делает online SQLite backup через штатную
операцию `.backup`, проверяет `application_id`, целостность и foreign keys. Результат
с уникальным именем сохраняется в `/var/backups/takt-accounts` (root 0700, файл 0600).
База **конфиденциальна** (включает хеши паролей/сеансов/приглашений и метаданные).
Не отправлять архив в Git, чат, публичную папку или незашифрованное облако.
Оператор должен организовать шифрованную отдельную копию, проверять восстановление
на отдельной staging-базе, свободное место и срок хранения. Скрипт намеренно не
удаляет старые копии и не включает автоматическое расписание.

Для обновления: проверить новый архив и совместимость версии схемы, создать
проверенную резервную копию, сохранить путь старого выпуска (`readlink -f
/opt/takt-accounts/current`), установить новый в отдельный каталог, остановить
Accounts, подготовить новую ссылку и переключить её атомарным rename (`mv -Tf` в
том же каталоге), запустить сервис и выполнить проверки. Relay не останавливать.

Если новый код не работает и схема базы **не изменилась**, остановить Accounts,
вернуть ссылку на проверенный старый выпуск и запустить. Если версия схемы менялась,
откатить только код недостаточно: использовать установленный порядок миграции или
согласованное восстановление сохранённой базы. Не копировать SQLite поверх открытой
базы, включая её `-wal`, `-shm` и `-journal`.

При восстановлении (отдельное осознанное действие оператора) остановить Accounts,
убедиться, что процесс полностью завершён, сохранить всю прежнюю директорию данных
в защищённый карантин и подготовить новую StateDirectory 0700. Установить заранее
проверенную резервную копию как `accounts.sqlite` с владельцем `takt-accounts` и
правами 0600. Не смешивать журнал/sidecar-файлы разных копий. **До запуска** для
схемы v1 отозвать восстановленные сеансы и приглашения, чтобы старые коды и токены
не стали действительны снова:

```sql
PRAGMA user_version; -- должно быть 1, иначе остановиться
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
