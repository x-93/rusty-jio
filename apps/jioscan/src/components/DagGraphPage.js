import { Container } from 'react-bootstrap';
import { useSearchParams } from 'react-router-dom';

const JGI_URL = process.env.REACT_APP_JGI_URL || '/jgi/';

function DagGraphPage() {
    const [searchParams] = useSearchParams();
    const activeBlock = (searchParams.get('block') || searchParams.get('hash') || '').trim();

    const iframeSrc = activeBlock
        ? `${JGI_URL}${JGI_URL.includes('?') ? '&' : '?'}hash=${encodeURIComponent(activeBlock)}`
        : JGI_URL;

    return (
        <Container fluid className="px-0" style={{ height: 'calc(100vh - 82px)' }}>
            <iframe
                title="JGI BlockDAG Visualizer"
                src={iframeSrc}
                style={{ width: '100%', height: '100%', border: 0, display: 'block' }}
            />
        </Container>
    );
}

export default DagGraphPage;
