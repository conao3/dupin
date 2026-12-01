use std::cell::RefCell;
use std::ptr::NonNull;

use block2::StackBlock;
use dupin_host_services::contacts::{self as service, Card, Entry};
use dupin_host_services::{OsAccess, ServiceError};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, Message};
use objc2_contacts::{
    CNAuthorizationStatus, CNContact, CNContactEmailAddressesKey, CNContactFetchRequest, CNContactFormatter,
    CNContactFormatterStyle, CNContactIdentifierKey, CNContactOrganizationNameKey, CNContactPhoneNumbersKey,
    CNContactSortOrder, CNContactStore, CNKeyDescriptor, CNLabeledValue, CNPhoneNumber,
};
use objc2_foundation::{NSArray, NSCopying, NSSecureCoding, NSString};

use crate::privacy::{Permission, Prompts, contacts_authorization};

/// `CNErrorCodeRecordDoesNotExist`: no contact has the identifier asked for.
const RECORD_DOES_NOT_EXIST: isize = 200;

thread_local! {
    static STORE: Retained<CNContactStore> = unsafe { CNContactStore::new() };
}

/// The people in Contacts, for the extension `contacts` service. It only reads Contacts access,
/// never requests it: the app asks on a deliberate action routed from it.
pub struct ContactStore(Prompts);

impl ContactStore {
    pub fn new(prompts: Prompts) -> Self {
        Self(prompts)
    }
}

impl service::Contacts for ContactStore {
    fn access(&self) -> OsAccess {
        self.0.status(Permission::Contacts).os_access()
    }

    fn each(&self, visit: &mut dyn FnMut(Card) -> bool) -> Result<(), ServiceError> {
        let visit = RefCell::new(visit);
        let block = StackBlock::new(|contact: NonNull<CNContact>, stop: NonNull<Bool>| {
            // SAFETY: Contacts hands the block a valid contact for the call's duration.
            let card = autoreleasepool(|_| card(unsafe { contact.as_ref() }));
            if !(visit.borrow_mut())(card) {
                // SAFETY: Contacts hands the block a valid pointer to its stop flag.
                unsafe { stop.write(Bool::YES) };
            }
        });
        let enumerated = autoreleasepool(|_| {
            STORE.with(|store| {
                // SAFETY: The request fetches only the keys `card` reads.
                unsafe {
                    let request =
                        CNContactFetchRequest::initWithKeysToFetch(CNContactFetchRequest::alloc(), &keys());
                    request.setSortOrder(CNContactSortOrder::UserDefault);
                    request.setUnifyResults(true);
                    let mut error = None;
                    let enumerated = store.enumerateContactsWithFetchRequest_error_usingBlock(
                        &request,
                        Some(&mut error),
                        &block,
                    );
                    match error {
                        Some(error) if !enumerated => Err(error.localizedDescription().to_string()),
                        _ => Ok(()),
                    }
                }
            })
        });
        revoked()?;
        enumerated.map_err(ServiceError::Failed)
    }

    fn card(&self, id: &str) -> Result<Option<Card>, ServiceError> {
        autoreleasepool(|_| {
            let found = STORE.with(|store| {
                // SAFETY: The read fetches only the keys `card` reads.
                unsafe {
                    store.unifiedContactWithIdentifier_keysToFetch_error(&NSString::from_str(id), &keys())
                }
            });
            revoked()?;
            match found {
                Ok(contact) => Ok(Some(card(&contact))),
                Err(error) if error.code() == RECORD_DOES_NOT_EXIST => Ok(None),
                Err(error) => Err(ServiceError::Failed(error.localizedDescription().to_string())),
            }
        })
    }
}

/// Contacts answers with no contacts when access was taken away meanwhile.
fn revoked() -> Result<(), ServiceError> {
    match contacts_authorization() {
        CNAuthorizationStatus::Authorized | CNAuthorizationStatus::Limited => Ok(()),
        _ => Err(ServiceError::PermissionDenied(service::PERMISSION)),
    }
}

/// The identifier, organisation, addresses, numbers, and whatever writing the full name needs.
fn keys() -> Retained<NSArray<ProtocolObject<dyn CNKeyDescriptor>>> {
    // SAFETY: These are Contacts' own key constants and the formatter's key descriptor.
    unsafe {
        let key = |key: &NSString| ProtocolObject::from_retained(key.retain());
        NSArray::from_retained_slice(&[
            key(CNContactIdentifierKey),
            key(CNContactOrganizationNameKey),
            key(CNContactEmailAddressesKey),
            key(CNContactPhoneNumbersKey),
            CNContactFormatter::descriptorForRequiredKeysForStyle(CNContactFormatterStyle::FullName),
        ])
    }
}

fn card(contact: &CNContact) -> Card {
    // SAFETY: Every property read here is one `keys` fetched.
    unsafe {
        let organization = contact.organizationName().to_string();
        Card {
            id: contact.identifier().to_string(),
            name: CNContactFormatter::stringFromContact_style(contact, CNContactFormatterStyle::FullName)
                .map(|name| name.to_string())
                .unwrap_or_default(),
            organization: (!organization.is_empty()).then_some(organization),
            emails: contact
                .emailAddresses()
                .iter()
                .take(service::MAX_ENTRIES * 2)
                .map(|email| Entry {
                    label: label(&email),
                    value: email.value().to_string(),
                })
                .collect(),
            phones: contact
                .phoneNumbers()
                .iter()
                .take(service::MAX_ENTRIES * 2)
                .map(|phone| Entry {
                    label: label(&phone),
                    value: phone.value().stringValue().to_string(),
                })
                .collect(),
        }
    }
}

/// The value's label as this Mac's language writes it, such as “home” for `_$!<Home>!$_`.
fn label<T: Message + NSCopying + NSSecureCoding>(value: &CNLabeledValue<T>) -> Option<String> {
    // SAFETY: Contacts localises any label, its own or a custom one.
    unsafe {
        let label = value.label()?;
        Some(CNLabeledValue::<CNPhoneNumber>::localizedStringForLabel(&label).to_string())
    }
}
