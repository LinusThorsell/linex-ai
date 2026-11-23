//! Fixed-origin Plane Cloud read/discovery adapter. No endpoint override exists.
mod http;
pub use http::PlaneAdapter;
mod webhook;
pub use webhook::PlaneSetupWebhookVerifier;

pub struct PlaneFactory;
impl linex_application::plane_ingestion::TicketReadFactory for PlaneFactory {
    fn create(
        &self,
        access: std::sync::Arc<dyn linex_application::ports::providers::TicketRequestAccess>,
    ) -> Result<
        std::sync::Arc<dyn linex_application::ports::providers::TicketProvider>,
        linex_application::ports::providers::ProviderFailure,
    > {
        PlaneAdapter::new(access).map(|adapter| {
            std::sync::Arc::new(adapter)
                as std::sync::Arc<dyn linex_application::ports::providers::TicketProvider>
        })
    }
}
impl linex_application::project_setup::service::TicketSetupFactory for PlaneFactory {
    fn create(
        &self,
        access: std::sync::Arc<dyn linex_application::ports::providers::TicketRequestAccess>,
    ) -> Result<
        std::sync::Arc<dyn linex_application::ports::providers::TicketSetupProvider>,
        linex_application::ports::providers::ProviderFailure,
    > {
        PlaneAdapter::new(access).map(|adapter| {
            std::sync::Arc::new(adapter)
                as std::sync::Arc<dyn linex_application::ports::providers::TicketSetupProvider>
        })
    }
}
impl linex_application::connections::service::TicketDiscoveryFactory for PlaneFactory {
    fn create(
        &self,
        access: std::sync::Arc<dyn linex_application::ports::providers::TicketRequestAccess>,
    ) -> Result<
        std::sync::Arc<dyn linex_application::ports::providers::TicketDiscoveryProvider>,
        linex_application::ports::providers::ProviderFailure,
    > {
        PlaneAdapter::new(access).map(|p| {
            std::sync::Arc::new(p)
                as std::sync::Arc<dyn linex_application::ports::providers::TicketDiscoveryProvider>
        })
    }
}
