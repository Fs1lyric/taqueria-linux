# security

only the latest release gets fixes. the app updates itself so thats what everyone runs anyway

## reporting

dont open a public issue for it. use [report a vulnerability](https://github.com/3otxe/taqueria/security/advisories/new) on the security tab so it stays private until its fixed

tell me what it is, how to make it happen n what someone could do with it. ill credit u in the release notes unless u dont want that

## what counts

- anything that leaks ur instagram session, cookies or tokens
- the updater running something that isnt a verified release
- the hidden webviews reaching anything outside instagram.com
- taqueria reading or writing files outside its own folders

instagram restricting ur account for using an unofficial client isnt a vulnerability, its in the readme disclaimer

## checking a download

every release from 0.2.15 on gets built n attested on github actions. check the exe came from this repo:

```
gh attestation verify taqueria-setup.exe --repo 3otxe/taqueria
```
