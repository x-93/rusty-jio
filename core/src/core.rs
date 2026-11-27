use std::sync::Arc;
use std::thread::JoinHandle;
use parking_lot::Mutex;
use crate::service::Service;

pub struct Core {
    services: Mutex<Vec<Arc<dyn Service>>>,
    join_handles: Mutex<Vec<JoinHandle<()>>>,
}

impl Core {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            services: Mutex::new(Vec::new()),
            join_handles: Mutex::new(Vec::new()),
        })
    }

    pub fn bind<S: Service>(&self, service: Arc<S>) {
        self.services.lock().push(service);
    }

    pub fn start(self: &Arc<Self>) {
        let services = self.services.lock().clone();
        for service in services {
            let handles = service.start(self.clone());
            self.join_handles.lock().extend(handles);
        }
    }

    pub fn stop(&self) {
        let services = self.services.lock().clone();
        for service in services {
            service.stop();
        }
    }
}

impl Default for Core {
    fn default() -> Self {
        Self {
            services: Mutex::new(Vec::new()),
            join_handles: Mutex::new(Vec::new()),
        }
    }
}
