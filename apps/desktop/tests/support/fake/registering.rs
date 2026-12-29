//! How the fake server lets people prove their address, and who may register there.

use clowdermeet_desktop::api::Failure;
use clowdermeet_desktop::backend::{AccountChange, By};
use clowdermeet_protocol::{
    Account, AccountId, ErrorCode, LoginOptions, MAX_DOMAINS, MAX_REGISTRATION_LINKS, MailCode,
    ManagedAccount, Password, Person, ProofStarted, ProofToken, RegisteringChange,
    RegisteringOffer, RegisteringSettings, RegistrationLinkCreated, RegistrationLinkEntry,
    RegistrationLinkId, RegistrationLinkToken, UnixMillis, WhoMayRegister,
};

use super::{
    FakeServer, SERVER_CLOCK, address, person, proper_address, proper_name, proper_password, room,
};

/// A mail with a code. The first code is 00000001, and each one after it is one more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mail {
    pub to: String,
    pub code: String,
}

/// Nobody can type it.
const NO_CODE: &str = "nobody knows it";

/// Somebody has begun to prove an address.
pub(super) struct Proof {
    token: ProofToken,
    email: String,
    what_for: WhatFor,
    /// None on a server without mail, which believes everybody.
    code: Option<String>,
    tries: u32,
    is_proven: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum WhatFor {
    Registering(Option<RegistrationLinkId>),
    NewPassword,
    NewEmail,
}

impl FakeServer {
    /// What was sent last.
    pub fn last_code(&self) -> String {
        let mails = self.mails.borrow();
        mails.last().expect("a mail was sent").code.clone()
    }

    /// Every proof is over. So it is after half an hour.
    pub fn forgets_proofs(&self) {
        self.proofs.borrow_mut().clear();
    }

    /// For whatever nobody on the way may read.
    pub(super) fn for_secrets<T>(
        &self,
        answer: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        match self.offers_login.get() {
            true => answer(),
            false => Err(Failure::NotEncrypted),
        }
    }

    pub(super) fn options(&self) -> LoginOptions {
        let mail = self.sends_mail.get();
        LoginOptions {
            registering: match self.who_may_register.get() {
                WhoMayRegister::Nobody => RegisteringOffer::Closed,
                WhoMayRegister::Domains | WhoMayRegister::Anybody if mail => RegisteringOffer::Free,
                _ => RegisteringOffer::Link,
            },
            mail,
            contact: self.contact.borrow().clone(),
            texts: self.has_texts(&room()),
        }
    }

    pub(super) fn begin_registering(
        &self,
        email: &str,
        link: Option<&RegistrationLinkToken>,
    ) -> Result<ProofStarted, Failure> {
        let email = proper_address(email)?;
        self.look_who_registers(&email, link.is_some())?;
        let link = link.map(|link| {
            let links = self.registration_links.borrow();
            let is_meant = |one: &&RegistrationLinkEntry| {
                let whole = registration_link(&one.id.0);
                RegistrationLinkToken::from_link(&whole).as_ref() == Some(link)
                    && one.uses < one.max_uses
            };
            let found = links.iter().find(is_meant).map(|one| one.id.clone());
            found.ok_or(Failure::Refused(ErrorCode::NotFound))
        });
        self.begin(email, WhatFor::Registering(link.transpose()?))
    }

    fn look_who_registers(&self, email: &str, has_link: bool) -> Result<(), Failure> {
        let mail = self.sends_mail.get();
        let refusal = match self.who_may_register.get() {
            WhoMayRegister::Nobody => ErrorCode::RegisteringClosed,
            _ if has_link => return Ok(()),
            WhoMayRegister::Anybody if mail => return Ok(()),
            WhoMayRegister::Domains if mail => {
                let domain = email.rsplit('@').next().unwrap_or_default();
                match self.domains.borrow().iter().any(|one| one == domain) {
                    true => return Ok(()),
                    false => ErrorCode::AddressNotAllowed,
                }
            }
            _ => ErrorCode::LinkNeeded,
        };
        Err(Failure::Refused(refusal))
    }

    /// The answer is the same without an account, but nobody gets a mail then.
    pub(super) fn begin_password_reset(&self, email: &str) -> Result<ProofStarted, Failure> {
        if !self.sends_mail.get() {
            return Err(Failure::Refused(ErrorCode::MailUnavailable));
        }
        let email = proper_address(email)?;
        self.begin(email, WhatFor::NewPassword)
    }

    pub(super) fn begin_new_email(
        &self,
        email: &str,
        current: Option<&Password>,
    ) -> Result<ProofStarted, Failure> {
        let email = proper_address(email)?;
        match current {
            None if self.account.borrow().email == email => {}
            None => return Err(Failure::Refused(ErrorCode::InvalidRequest)),
            Some(password) => self.check_password(password)?,
        }
        self.begin(email, WhatFor::NewEmail)
    }

    pub(super) fn check_password(&self, password: &Password) -> Result<(), Failure> {
        match password.0 == *self.password.borrow() {
            true => Ok(()),
            false => Err(Failure::Refused(ErrorCode::LoginFailed)),
        }
    }

    fn begin(&self, email: String, what_for: WhatFor) -> Result<ProofStarted, Failure> {
        let needs_code = self.sends_mail.get();
        let is_reached = what_for != WhatFor::NewPassword || self.has_account(&email);
        let mut proofs = self.proofs.borrow_mut();
        let token = ProofToken(format!("proof-{}", proofs.len() + 1));
        proofs.push(Proof {
            token: token.clone(),
            code: needs_code.then(|| self.send_code(&email, is_reached)),
            email,
            what_for,
            tries: 0,
            is_proven: !needs_code,
        });
        Ok(ProofStarted {
            proof: token,
            needs_code,
        })
    }

    fn send_code(&self, to: &str, is_reached: bool) -> String {
        if !is_reached {
            return NO_CODE.into();
        }
        let mut mails = self.mails.borrow_mut();
        let code = format!("{:08}", mails.len() + 1);
        mails.push(Mail {
            to: to.into(),
            code: code.clone(),
        });
        code
    }

    /// Does this with a proof that is there.
    fn with_proof<T>(
        &self,
        token: &ProofToken,
        act: impl FnOnce(&mut Proof) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut proofs = self.proofs.borrow_mut();
        let proof = proofs.iter_mut().find(|proof| proof.token == *token);
        act(proof.ok_or(Failure::Refused(ErrorCode::NotFound))?)
    }

    pub(super) fn look_at_code(&self, token: &ProofToken, code: &MailCode) -> Result<(), Failure> {
        self.with_proof(token, |proof| match proof.what_for {
            WhatFor::NewEmail => Err(Failure::Refused(ErrorCode::NotFound)),
            WhatFor::Registering(_) | WhatFor::NewPassword => proof.take(code),
        })
    }

    pub(super) fn send_another_code(&self, token: &ProofToken) -> Result<(), Failure> {
        self.with_proof(token, |proof| {
            if proof.is_proven {
                return Err(Failure::Refused(ErrorCode::Conflict));
            }
            if !self.sends_mail.get() {
                return Err(Failure::Refused(ErrorCode::MailUnavailable));
            }
            let is_reached =
                proof.what_for != WhatFor::NewPassword || self.has_account(&proof.email);
            proof.code = Some(self.send_code(&proof.email, is_reached));
            proof.tries = 0;
            Ok(())
        })
    }

    fn end_proof(&self, token: &ProofToken) {
        self.proofs
            .borrow_mut()
            .retain(|proof| proof.token != *token);
    }

    /// The new account is the one that is logged in from then on, and the one before is one of the others.
    pub(super) fn finish_registering(
        &self,
        token: &ProofToken,
        name: &str,
        password: &Password,
    ) -> Result<Account, Failure> {
        let (email, link) = self.with_proof(token, |proof| match &proof.what_for {
            WhatFor::Registering(link) if proof.is_proven => {
                Ok((proof.email.clone(), link.clone()))
            }
            _ => Err(Failure::Refused(ErrorCode::NotFound)),
        })?;
        let display_name = proper_name(name)?;
        proper_password(password)?;
        self.look_who_registers(&email, link.is_some())?;
        if self.has_account(&email) {
            return Err(Failure::Refused(ErrorCode::AddressTaken));
        }
        if let Some(link) = link {
            let mut links = self.registration_links.borrow_mut();
            let working = links
                .iter_mut()
                .find(|one| one.id == link && one.uses < one.max_uses);
            working.ok_or(Failure::Refused(ErrorCode::LinkNeeded))?.uses += 1;
        }
        self.end_proof(token);
        let before = self.own_managed();
        let number = self.others.borrow().len();
        self.others.borrow_mut().push(before);
        self.account.replace(Account {
            id: AccountId(format!("new-account-{number}")),
            email,
            display_name,
            is_admin: false,
            email_proven: self.sends_mail.get(),
        });
        self.password.replace(password.0.clone());
        Ok(self.let_log_in(By::Proof))
    }

    /// Only 参加者A comes this far, because the others have no password here that could change.
    pub(super) fn finish_password_reset(
        &self,
        token: &ProofToken,
        password: &Password,
    ) -> Result<Account, Failure> {
        let gone = || Failure::Refused(ErrorCode::NotFound);
        let email = self.with_proof(token, |proof| {
            match proof.what_for == WhatFor::NewPassword && proof.is_proven {
                true => Ok(proof.email.clone()),
                false => Err(gone()),
            }
        })?;
        proper_password(password)?;
        if self.account.borrow().email != email {
            return Err(gone());
        }
        self.set_password(password);
        Ok(self.let_log_in(By::Proof))
    }

    /// Whatever somebody could do with the password from before ends.
    pub(super) fn set_password(&self, password: &Password) {
        self.password.replace(password.0.clone());
        self.logins.borrow_mut().retain(|login| login.current);
        self.end_resets();
        let own = self.account.borrow().id.clone();
        self.registration_links
            .borrow_mut()
            .retain(|link| link.made_by.id != own);
    }

    /// Of 参加者A. The proofs stay, as those of an address without an account.
    pub(super) fn end_resets(&self) {
        let own = self.account.borrow().email.clone();
        for proof in self.proofs.borrow_mut().iter_mut() {
            if proof.what_for == WhatFor::NewPassword && proof.email == own {
                proof.is_proven = false;
                proof.code = Some(NO_CODE.into());
            }
        }
    }

    pub(super) fn take_new_email(
        &self,
        token: &ProofToken,
        code: Option<&MailCode>,
    ) -> Result<Account, Failure> {
        let (email, was_mailed) = self.with_proof(token, |proof| {
            if proof.what_for != WhatFor::NewEmail {
                return Err(Failure::Refused(ErrorCode::NotFound));
            }
            match code {
                Some(code) => proof.take(code)?,
                None if proof.is_proven => {}
                None => return Err(Failure::Refused(ErrorCode::InvalidRequest)),
            }
            Ok((proof.email.clone(), proof.code.is_some()))
        })?;
        if self.others.borrow().iter().any(|one| one.email == email) {
            return Err(Failure::Refused(ErrorCode::AddressTaken));
        }
        self.end_proof(token);
        let mut account = self.account.borrow_mut();
        account.email = email;
        account.email_proven = was_mailed;
        Ok(account.clone())
    }

    pub(super) fn registering_settings(&self) -> RegisteringSettings {
        RegisteringSettings {
            who: self.who_may_register.get(),
            domains: self.domains.borrow().clone(),
            mail: self.sends_mail.get(),
        }
    }

    pub(super) fn change_registering(
        &self,
        RegisteringChange { who, domains }: RegisteringChange,
    ) -> Result<RegisteringSettings, Failure> {
        let needs_mail = matches!(who, WhoMayRegister::Domains | WhoMayRegister::Anybody);
        let is_domain = |domain: &String| {
            let parts = domain.split('.').count();
            parts > 1 && !domain.contains(['@', ' ', '/']) && !domain.split('.').any(str::is_empty)
        };
        let is_proper = domains.len() <= MAX_DOMAINS
            && domains.iter().all(is_domain)
            && (who != WhoMayRegister::Domains || !domains.is_empty())
            && (self.sends_mail.get() || !needs_mail);
        if !is_proper {
            return Err(Failure::Refused(ErrorCode::InvalidRequest));
        }
        self.who_may_register.set(who);
        self.domains.replace(domains);
        Ok(self.registering_settings())
    }

    pub(super) fn make_link(&self, max_uses: u32) -> Result<RegistrationLinkCreated, Failure> {
        if ![1, 10, 100].contains(&max_uses) {
            return Err(Failure::Refused(ErrorCode::InvalidRequest));
        }
        let mut links = self.registration_links.borrow_mut();
        if links.len() >= MAX_REGISTRATION_LINKS {
            return Err(Failure::Refused(ErrorCode::Conflict));
        }
        let id = format!("link-{}", links.len() + 1);
        let account = self.account.borrow();
        let link = RegistrationLinkEntry {
            made_by: Person {
                id: account.id.clone(),
                display_name: account.display_name.clone(),
            },
            max_uses,
            ..registration_link_entry(&id)
        };
        links.insert(0, link.clone());
        Ok(RegistrationLinkCreated {
            link,
            url: registration_link(&id),
        })
    }

    pub(super) fn change_managed(
        &self,
        id: &AccountId,
        change: AccountChange,
        by: Option<&Password>,
    ) -> Result<ManagedAccount, Failure> {
        if change == AccountChange::MakeAdministrator {
            let by = by.ok_or(Failure::Refused(ErrorCode::InvalidRequest))?;
            self.check_password(by)?;
        }
        if self.account.borrow().id == *id {
            return match change {
                AccountChange::Stop | AccountChange::TakeRoleAway => {
                    Err(Failure::Refused(ErrorCode::Conflict))
                }
                AccountChange::Resume | AccountChange::MakeAdministrator => Ok(self.own_managed()),
            };
        }
        let mut others = self.others.borrow_mut();
        let account = others.iter_mut().find(|account| account.id == *id);
        let account = account.ok_or(Failure::Refused(ErrorCode::NotFound))?;
        match change {
            AccountChange::Stop => {
                account.disabled = true;
                account.has_password = false;
                // It does not come back when the account goes on.
                account.is_admin = false;
            }
            AccountChange::Resume => account.disabled = false,
            AccountChange::MakeAdministrator => account.is_admin = true,
            AccountChange::TakeRoleAway => account.is_admin = false,
        }
        if !account.is_admin {
            // What they have made for others ends with the right to do so.
            let mut links = self.registration_links.borrow_mut();
            links.retain(|link| link.made_by.id != *id);
        }
        Ok(account.clone())
    }
}

impl Proof {
    /// Four may be wrong. The fifth wrong one says that it is over, and then not even the right one counts.
    fn take(&mut self, code: &MailCode) -> Result<(), Failure> {
        let Some(right) = &self.code else {
            return Ok(());
        };
        let is_right = code.digits() == *right;
        if self.is_proven && is_right {
            return Ok(());
        }
        if self.tries >= 5 {
            return Err(Failure::Refused(ErrorCode::CodeOver));
        }
        self.tries += 1;
        if !is_right {
            return Err(Failure::Refused(match self.tries >= 5 {
                true => ErrorCode::CodeOver,
                false => ErrorCode::CodeWrong,
            }));
        }
        self.is_proven = true;
        Ok(())
    }
}

/// For one person, by 参加者A, a moment ago. Nobody has used it yet.
pub fn registration_link_entry(id: &str) -> RegistrationLinkEntry {
    const WEEK: u64 = 7 * 24 * 60 * 60 * 1000;
    let UnixMillis(now) = SERVER_CLOCK.now();
    let url = registration_link(id);
    RegistrationLinkEntry {
        id: RegistrationLinkId(id.into()),
        made_by: person("a"),
        created_at: UnixMillis(now),
        expires_at: UnixMillis(now + WEEK),
        max_uses: 1,
        uses: 0,
        ending: url[url.len() - 4..].into(),
    }
}

/// The whole link with this id. Like one of the server it ends in 64 digits.
pub fn registration_link(id: &str) -> String {
    let digits: String = id.bytes().map(|byte| format!("{byte:02x}")).collect();
    address(&format!("register#{digits:0>64}")).into()
}
